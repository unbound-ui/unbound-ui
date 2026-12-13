//! `unbound-ui` 门面层模块化设置封装、开箱即用画布视图与可选 JSON 持久化适配器。
//!
//! 严格遵循 ADR-0062 分层红线：
//! - 核心引擎与声明式渲染器（`unbound-app::settings_system`）保持纯内存、零磁盘 I/O；
//! - 本模块在门面层提供完全可选的 [`JsonSettingsStore`] 文件持久化适配器（原子临时文件替换，
//!   缺失或损坏时安全回退默认配置，绝不 panic）；
//! - 提供面向 `UnboundApp` + `UiCanvas` + `NavigationShell` 应用的 [`SettingsCanvasView`]，
//!   支持开箱即用的 Win11 左侧导航、全局搜索、实时预览卡与五大内置模块交互。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use unbound_gpu::data::{
    BlendMode, GpuPayload, GpuPrimitiveInstance, PrimFlags, PrimType, SubElement,
};
use unbound_icons::{FluentIcon, IconSource};
use unbound_math::{Color, Rect, Vec2};
use unbound_theme::{MAX_APP_ZOOM, MIN_APP_ZOOM, ThemeKind, Token, step_ui_scale, typography};
use unbound_widgets::primitive::{instance, outlined};
use unbound_widgets::{
    ButtonDesc, ButtonSize, ButtonVariant, ColorSwatchDesc, PointerPhase, SliderDesc, SwitchDesc,
    WidgetOutput, emit_color_swatch,
};

pub use unbound_app::i18n::Locale;
pub use unbound_app::settings::{
    SettingsCard, SettingsCardDensity, SettingsCardGroup, SettingsCardIconPolicy,
    SettingsExpandableListItem, SettingsExpanderBody, SettingsHeroHeader, SettingsIconSlot,
    SettingsIconSlotWidget, SettingsListItemCard, SettingsListToolbar, SettingsPage,
    SettingsSection, SettingsUpdateHero, format_settings_metadata,
};
pub use unbound_settings::{
    ANIMATION_SPEED_PRESETS, AccentMode, AppearanceSettings, BG_BLUR_PRESETS, BG_OPACITY_PRESETS,
    BG_SCRIM_PRESETS, BackdropPreferenceKind, BuiltinSettingsModule, CONTENT_SCROLL_PERSIST_KEY,
    DEFAULT_BACKDROP_STRENGTH, DEFAULT_EXPANDED_SECTIONS, DEFAULT_FALLBACK_ACCENT_RGB,
    DEFAULT_LOCALE_TAG, DEFAULT_SETTINGS_MAX_SEARCH_RESULTS, DEFAULT_SETTINGS_SIDEBAR_WIDTH,
    DevToolsPolicy, DisplaySettings, FONT_SCALE_PRESETS, FULL_PAGE_SEARCH_SCROLL_PERSIST_KEY,
    LanguageSettings, LocaleOption, LocalizedText, MAX_RECENT_ACCENT_COLORS, MONO_FONT_PRESETS,
    NARROW_SETTINGS_SIDEBAR_WIDTH, NAV_SCROLL_PERSIST_KEY, NoopSettingsHooks, PROMPT_ACTION_ASK,
    PROMPT_ACTION_WINDOW_CLOSE_EXIT, PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY,
    PROMPT_ID_WINDOW_CLOSE, PreviewBackdropVisual, PromptActionOption, PromptDecisionError,
    PromptDecisionRecord, PromptDecisionRegistry, PromptDecisionStore, PromptDescriptor,
    PromptDisplayPlacement, PromptSuppressionScope, PromptsAndBehaviorSettings,
    SETTINGS_ACCENT_HEX_INPUT_KEY, SETTINGS_BG_HEX_INPUT_KEY, SETTINGS_BREADCRUMB_HEADER_KEY,
    SETTINGS_DEVTOOLS_OPEN_KEY, SETTINGS_EXPANDER_CORNER_KEY, SETTINGS_PAGE_TRANSITION_KEY,
    SETTINGS_PROMPT_CLEAR_ALL_KEY, SETTINGS_SEARCH_DROPDOWN_KEY,
    SETTINGS_SEARCH_HIT_COUNT_BADGE_KEY, SETTINGS_SEARCH_INPUT_KEY, SETTINGS_SELECT_BACKDROP_KEY,
    SETTINGS_SELECT_BG_BLUR_KEY, SETTINGS_SELECT_CORNER_PRESET_KEY,
    SETTINGS_SELECT_CORNER_SCALE_KEY, SETTINGS_SELECT_DEVTOOLS_POLICY_KEY,
    SETTINGS_SELECT_SURFACE_STYLE_KEY, SETTINGS_SELECT_WINDOW_CLOSE_KEY,
    SETTINGS_SIDEBAR_NARROW_WIDTH_BREAKPOINT, SETTINGS_SLIDER_BACKDROP_STRENGTH_KEY,
    SETTINGS_SLIDER_CORNER_N_KEY, SETTINGS_THEME_CARD_DARK_KEY,
    SETTINGS_THEME_CARD_HIGH_CONTRAST_KEY, SETTINGS_THEME_CARD_LIGHT_KEY,
    SETTINGS_THEME_CARD_SYSTEM_KEY, SLIDESHOW_INTERVAL_PRESETS, SettingsActionDecoder,
    SettingsBadge, SettingsEvent, SettingsExtensionSlot, SettingsItemMeta, SettingsKeyOutcome,
    SettingsModuleDescriptor, SettingsModuleId, SettingsModuleKind, SettingsModulePlacement,
    SettingsRegistry, SettingsRenderHooks, SettingsSearchHit, SettingsSearchIndex,
    SettingsSearchResultMode, SettingsSidebarSurface, SettingsState, SettingsStrings,
    SettingsViewBuilderExt, SettingsViewConfig, SettingsViewState, UI_FONT_PRESETS,
    UI_SCALE_PRESETS, apply_event, backdrop_preference_to_window_backdrop, decode_action_key,
    encode_action_key, format_hex_rgb, parse_hex_rgb, render_builtin_module_cards,
    render_builtin_module_cards_with_hooks, render_settings_preview_card, render_settings_view,
    render_theme_preview_card_selector, sanitize_backdrop_strength,
    settings_prompt_decision_clear_key, settings_prompt_decision_select_key,
    window_close_prompt_descriptor,
};
pub use unbound_theme::{
    AccentBrand, BackgroundFit, BackgroundMode, BackgroundSettings, CornerContext, CornerOverride,
    CornerPreset, CornerRadiusScale, CornerRole, CornerSettings, DEFAULT_BACKGROUND_BLUR_STRENGTH,
    FontSettings, MAX_BACKGROUND_BLUR_RADIUS, MotionSettings, ReducedMotionMode, ResolvedCorner,
    SurfaceOverride, SurfaceRecipe, SurfaceRole, SurfaceStyle, ThemePreference,
    WIN11_ACCENT_PALETTE, WIN11_SOLID_BACKGROUND_PALETTE, WindowCornerTier, background_blur_radius,
    compute_readability_scrim, compute_readability_scrim_for_surface,
    resolve_effective_backdrop_preference,
};
pub use unbound_widgets::{
    CORNER_PREVIEW_HEIGHT, CORNER_PREVIEW_WIDTH, CornerPreviewDesc, SettingsPreviewCardDesc,
    ThemeModeToggleDesc, emit_corner_preview, emit_settings_preview_card, emit_theme_mode_toggle,
};

use crate::app::{AppContext, BackdropPreference};
use crate::canvas::UiCanvas;
use crate::layout::WidgetRouter;

/// 可选 JSON 文件设置持久化适配器（仅存在于 `unbound-ui` 门面层，零强制 I/O）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonSettingsStore {
    path: PathBuf,
}

impl JsonSettingsStore {
    /// 基于目标配置文件路径创建持久化适配器。
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// 返回当前绑定的配置文件路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 从磁盘读取并反序列化 [`SettingsState`]；若文件不存在、无法读取或 JSON 损坏，
    /// 安全回退至 [`SettingsState::default`]，绝不 panic。
    #[must_use]
    pub fn load_or_default(&self) -> SettingsState {
        let Ok(raw) = fs::read_to_string(&self.path) else {
            return SettingsState::default();
        };
        serde_json::from_str::<SettingsState>(&raw).unwrap_or_default()
    }

    /// 将 [`SettingsState`] 以美化 JSON 格式原子写入磁盘（先写同目录临时文件再 `rename`，避免半写损坏）。
    ///
    /// # Errors
    /// 创建父目录、序列化、写临时文件或原子重命名失败时返回对应 [`io::Error`]。
    pub fn save(&self, state: &SettingsState) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let encoded = serde_json::to_string_pretty(state)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;

        let file_name = self
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("settings.json");
        static TMP_SAVE_SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = TMP_SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp_name = format!(".{file_name}.tmp.{}.{seq}", std::process::id());
        let tmp_path = match self.path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
            _ => PathBuf::from(tmp_name),
        };

        fs::write(&tmp_path, encoded.as_bytes())?;
        if let Err(err) = fs::rename(&tmp_path, &self.path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(err);
        }
        Ok(())
    }
}

/// 画布设置视图当前聚焦的文本输入目标。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum CanvasInputTarget {
    Search,
    AccentHex,
    BackgroundHex,
}

/// 画布设置视图内部交互动作枚举。
#[derive(Clone, Debug, PartialEq)]
enum CanvasAction {
    FocusInput(CanvasInputTarget),
    NavigateModule(SettingsModuleId),
    NavigateSearchHit {
        module_id: SettingsModuleId,
        subpage_id: Option<String>,
        item_id: String,
    },
    NavigateBack,
    ApplyHexAccent,
    ApplyHexBackground,
    SetBackdropStrengthTrack(Rect),
    Emit(SettingsEvent),
}

/// 面向 `UnboundApp` + `UiCanvas` + `NavigationShell` 应用的开箱即用 Win11 设置画布视图。
#[derive(Clone, Debug)]
pub struct SettingsCanvasView {
    /// 当前设置数据状态。
    pub state: SettingsState,
    /// 当前已注册模块与开放语种表。
    pub registry: SettingsRegistry,
    /// 当前视图交互与导航瞬态状态。
    pub view_state: SettingsViewState,
    /// 当前操作系统是否处于深色模式。
    pub system_dark: bool,
    /// 可选操作系统强调色。
    pub system_accent: Option<Color>,
    /// 只读操作系统透明效果策略（关闭时预览卡同步回退纯色展示，不改写用户偏好）。
    pub system_transparency_enabled: bool,
    /// 是否在画布内部渲染左侧模块导航栏（若外层已由 `NavigationShell` 接管可设为 `false`）。
    pub show_sidebar: bool,
    /// 宿主是否支持托盘/主窗口关闭行为策略（默认 `false`；仅声明支持时展示关闭主窗口行为行）。
    pub supports_window_close_policy: bool,
    scroll_y: f32,
    max_scroll_y: f32,
    active_input: Option<CanvasInputTarget>,
    active_slider_drag: Option<Rect>,
    content_clip: Option<Rect>,
    next_widget_node_id: u64,
    router: WidgetRouter<CanvasAction>,
}

impl Default for SettingsCanvasView {
    fn default() -> Self {
        Self::with_defaults()
    }
}

impl SettingsCanvasView {
    /// 使用指定设置状态与模块注册表创建画布视图。
    #[must_use]
    pub fn new(state: SettingsState, registry: SettingsRegistry) -> Self {
        let mut view_state = SettingsViewState::new();
        view_state.backdrop_strength_input = state.appearance.effective_backdrop_strength();
        if let Some(first) = registry.modules().first() {
            view_state.active_module = first.id.clone();
        }
        Self {
            state,
            registry,
            view_state,
            system_dark: true,
            system_accent: None,
            system_transparency_enabled: true,
            show_sidebar: true,
            supports_window_close_policy: false,
            scroll_y: 0.0,
            max_scroll_y: 0.0,
            active_input: None,
            active_slider_drag: None,
            content_clip: None,
            next_widget_node_id: 8100,
            router: WidgetRouter::new(),
        }
    }

    /// 使用全部五大内置模块与默认配置创建画布视图。
    #[must_use]
    pub fn with_defaults() -> Self {
        Self::new(
            SettingsState::default(),
            SettingsRegistry::with_default_modules(),
        )
    }

    /// 控制是否在画布内部渲染左侧模块导航栏。
    #[must_use]
    pub const fn with_sidebar(mut self, show_sidebar: bool) -> Self {
        self.show_sidebar = show_sidebar;
        self
    }

    /// 声明宿主是否支持托盘/主窗口关闭行为策略（默认 `false`）。
    #[must_use]
    pub const fn with_window_close_policy(mut self, supported: bool) -> Self {
        self.supports_window_close_policy = supported;
        self
    }

    /// 更新当前操作系统深浅色状态。
    pub fn apply_system_dark(&mut self, dark: bool) {
        self.system_dark = dark;
    }

    /// 更新当前操作系统强调色。
    pub fn apply_system_accent(&mut self, accent: Option<Color>) {
        self.system_accent = accent;
    }

    /// 更新只读操作系统透明效果策略（供顶部预览卡同步降级展示）。
    pub fn apply_system_transparency(&mut self, enabled: bool) {
        self.system_transparency_enabled = enabled;
    }

    /// 解析当前实际生效的 [`ThemeKind`]。
    #[must_use]
    pub const fn effective_theme_kind(&self) -> ThemeKind {
        self.state.effective_theme_kind(self.system_dark)
    }

    /// 将当前设置视图中的主题、表面材质、圆角、有效窗口后景材质、后景效果强度与界面缩放同步至门面 [`AppContext`]。
    pub fn sync_to_app_context(&self, ctx: &mut AppContext) {
        apply_settings_to_facade_context(&self.state, ctx, self.system_dark);
    }

    /// 按标准三态顺序循环切换主题（`Light -> Dark -> System -> Light`），同步更新本地状态并返回事件。
    pub fn cycle_theme_three_state(&mut self) -> SettingsEvent {
        let next = self.state.appearance.theme.cycle_three_state();
        let ev = SettingsEvent::ThemeChanged(next);
        apply_event(&mut self.state, &ev);
        ev
    }

    /// 返回当前是否正在拖拽画布内的后景强度滑块。
    #[must_use]
    pub const fn is_dragging_slider(&self) -> bool {
        self.active_slider_drag.is_some()
    }

    /// 处理鼠标左键按下：命中滑块轨道时立即捕获拖拽状态并同步产出实时预览事件。
    pub fn handle_pointer_down(&mut self, pos: Vec2) -> Vec<SettingsEvent> {
        let Some(CanvasAction::SetBackdropStrengthTrack(track_rect)) = self.router.hit_test(pos)
        else {
            self.active_slider_drag = None;
            return Vec::new();
        };
        self.active_input = None;
        self.active_slider_drag = Some(track_rect);
        let strength = slider_value_from_x(pos.x, track_rect);
        self.view_state.backdrop_strength_input = strength;
        let ev = SettingsEvent::BackdropStrengthChanged(strength);
        apply_event(&mut self.state, &ev);
        vec![ev]
    }

    /// 处理指针移动：更新悬停状态，并在滑块拖拽捕获期间逐帧发射实时预览事件（60fps 连续调强）。
    ///
    /// 返回 `(needs_redraw, events)`：悬停目标或滑块数值发生可见变化时 `needs_redraw` 为 `true`。
    pub fn handle_pointer_move(&mut self, pos: Vec2) -> (bool, Vec<SettingsEvent>) {
        let hover_changed = self.router.on_pointer_move(pos);
        let Some(track_rect) = self.active_slider_drag else {
            return (hover_changed, Vec::new());
        };
        let strength = slider_value_from_x(pos.x, track_rect);
        if (self.state.appearance.effective_backdrop_strength() - strength).abs() < 1e-4 {
            return (hover_changed, Vec::new());
        }
        self.view_state.backdrop_strength_input = strength;
        let ev = SettingsEvent::BackdropStrengthChanged(strength);
        apply_event(&mut self.state, &ev);
        (true, vec![ev])
    }

    /// 处理鼠标左键抬起，释放滑块拖拽捕获；若刚刚结束一次拖拽则返回 `true` 提示宿主重绘。
    pub fn handle_pointer_up(&mut self) -> bool {
        self.active_slider_drag.take().is_some()
    }

    /// 处理指针移动并更新悬停状态；当悬停目标变化或拖拽滑块值变化时返回 `true` 提示宿主重绘。
    pub fn on_pointer_move(&mut self, pos: Vec2) -> bool {
        let (changed, events) = self.handle_pointer_move(pos);
        changed || !events.is_empty()
    }

    /// 处理鼠标左键点击，执行状态归约并返回本帧产生的强类型 [`SettingsEvent`] 列表。
    pub fn handle_click(&mut self, pos: Vec2) -> Vec<SettingsEvent> {
        let was_dragging_slider = self.active_slider_drag.take().is_some();
        let Some(action) = self.router.hit_test(pos) else {
            self.active_input = None;
            return Vec::new();
        };

        let mut events = Vec::new();
        match action {
            CanvasAction::FocusInput(target) => {
                self.active_input = Some(target);
            }
            CanvasAction::NavigateModule(module_id) => {
                self.active_input = None;
                self.view_state.navigate_to(module_id.clone(), None);
                self.view_state.highlighted_item_id = None;
                self.scroll_y = 0.0;
                events.push(SettingsEvent::ModuleNavigated {
                    module_id,
                    subpage_id: None,
                });
            }
            CanvasAction::NavigateSearchHit {
                module_id,
                subpage_id,
                item_id,
            } => {
                self.active_input = None;
                self.view_state
                    .navigate_to(module_id.clone(), subpage_id.clone());
                self.view_state.highlighted_item_id = Some(item_id);
                self.view_state.search_dropdown_open = false;
                self.scroll_y = 0.0;
                events.push(SettingsEvent::ModuleNavigated {
                    module_id,
                    subpage_id,
                });
            }
            CanvasAction::NavigateBack => {
                self.view_state.pop_subpage();
                events.push(SettingsEvent::ModuleNavigated {
                    module_id: self.view_state.active_module.clone(),
                    subpage_id: self.view_state.current_subpage().map(str::to_owned),
                });
            }
            CanvasAction::ApplyHexAccent => {
                if let Some(rgb) = parse_hex_rgb(&self.view_state.hex_input) {
                    self.view_state.hex_input = format_hex_rgb(rgb);
                    let ev = SettingsEvent::AccentModeChanged(AccentMode::Custom(rgb));
                    apply_event(&mut self.state, &ev);
                    events.push(ev);
                }
            }
            CanvasAction::ApplyHexBackground => {
                if let Some(rgb) = parse_hex_rgb(&self.view_state.hex_input) {
                    self.view_state.hex_input = format_hex_rgb(rgb);
                    let mut bg = self.state.background.clone();
                    bg.mode = BackgroundMode::SolidColor;
                    bg.solid_color = rgb;
                    let ev = SettingsEvent::BackgroundChanged(bg);
                    apply_event(&mut self.state, &ev);
                    events.push(ev);
                }
            }
            CanvasAction::SetBackdropStrengthTrack(track_rect) => {
                self.active_input = None;
                let strength = slider_value_from_x(pos.x, track_rect);
                // 若此前已通过 handle_pointer_down / handle_pointer_move 完成同一数值的拖拽归约，
                // 避免抬起后的点击事件重复发射相同事件。
                if !was_dragging_slider
                    || (self.state.appearance.effective_backdrop_strength() - strength).abs()
                        >= 1e-4
                {
                    self.view_state.backdrop_strength_input = strength;
                    let ev = SettingsEvent::BackdropStrengthChanged(strength);
                    apply_event(&mut self.state, &ev);
                    events.push(ev);
                }
            }
            CanvasAction::Emit(ev) => {
                self.active_input = None;
                apply_event(&mut self.state, &ev);
                self.view_state.backdrop_strength_input =
                    self.state.appearance.effective_backdrop_strength();
                events.push(ev);
            }
        }
        events
    }

    /// 处理字符输入（优先路由至当前聚焦的搜索框或 Hex 颜色输入框；未聚焦时默认输入搜索框）。
    pub fn handle_text_input(&mut self, ch: char) {
        if ch.is_control() {
            return;
        }
        match self.active_input.unwrap_or(CanvasInputTarget::Search) {
            CanvasInputTarget::Search => {
                if self.registry.search_enabled() {
                    self.view_state.search_query.push(ch);
                    self.view_state.search_dropdown_open = true;
                }
            }
            CanvasInputTarget::AccentHex | CanvasInputTarget::BackgroundHex => {
                if self.view_state.hex_input.len() < 9
                    && (ch.is_ascii_hexdigit() || ch == '#' || ch == 'x' || ch == 'X')
                {
                    self.view_state.hex_input.push(ch);
                }
            }
        }
    }

    /// 处理退格键删除当前聚焦输入框末尾字符。
    pub fn handle_backspace(&mut self) {
        match self.active_input.unwrap_or(CanvasInputTarget::Search) {
            CanvasInputTarget::Search => {
                self.view_state.search_query.pop();
                if self.view_state.search_query.trim().is_empty() {
                    self.view_state.search_dropdown_open = false;
                }
            }
            CanvasInputTarget::AccentHex | CanvasInputTarget::BackgroundHex => {
                self.view_state.hex_input.pop();
            }
        }
    }

    /// 处理滚轮垂直滚动（`delta_y > 0` 向下滚动查看更下方内容）。
    pub fn handle_scroll(&mut self, delta_y: f32) {
        if !delta_y.is_finite() {
            return;
        }
        self.scroll_y = (self.scroll_y + delta_y).clamp(0.0, self.max_scroll_y);
    }

    /// 在 `UiCanvas` 上直接渲染完整的 Win11 模块化设置页并记录全部可点击热区。
    pub fn render(&mut self, canvas: &mut UiCanvas<'_>, rect: Rect, locale: Locale) {
        self.render_with_custom(canvas, rect, locale, |_, _, _, _| {});
    }

    /// 在 `UiCanvas` 上渲染设置页，并允许宿主通过回调绘制自定义业务模块内容。
    pub fn render_with_custom(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        rect: Rect,
        locale: Locale,
        mut custom_drawer: impl FnMut(&mut UiCanvas<'_>, Rect, &str, Option<&str>),
    ) {
        self.router.begin_frame();
        self.content_clip = None;
        self.next_widget_node_id = 8100;
        if rect.size.x <= 1.0 || rect.size.y <= 1.0 {
            return;
        }

        let strings = SettingsStrings::for_locale(locale);
        let sidebar_visible = self.show_sidebar && rect.size.x >= 560.0;
        let sidebar_w = if sidebar_visible {
            240.0_f32.min(rect.size.x * 0.34)
        } else {
            0.0
        };

        if sidebar_visible {
            let sidebar_rect = Rect::new(rect.origin.x, rect.origin.y, sidebar_w, rect.size.y);
            self.draw_sidebar(canvas, sidebar_rect, locale, &strings);
        }

        let content_rect = Rect::new(
            rect.origin.x + sidebar_w,
            rect.origin.y,
            (rect.size.x - sidebar_w).max(0.0),
            rect.size.y,
        );
        self.draw_content(canvas, content_rect, locale, &strings, &mut custom_drawer);
    }

    /// 绘制左侧模块导航栏与实时搜索过滤列表。
    fn draw_sidebar(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        rect: Rect,
        locale: Locale,
        strings: &SettingsStrings,
    ) {
        canvas.rect(rect, 0.0, Token::NAV_BG);
        // 右侧 1px 分隔线。
        canvas.rect(
            Rect::new(rect.max().x - 1.0, rect.origin.y, 1.0, rect.size.y),
            0.0,
            Token::DIVIDER,
        );

        // 侧栏统一消费 `SETTINGS_SIDEBAR_PADDING_X`（12px 左右对称内边距），标题与搜索框零额外水平内缩。
        let nav_pad = typography::geometry::SETTINGS_SIDEBAR_PADDING_X;
        let nav_w = (rect.size.x - nav_pad * 2.0).max(0.0);
        let header_pad = nav_pad;
        let header_w = (rect.size.x - header_pad * 2.0).max(0.0);
        let mut y = rect.origin.y + 16.0;

        // 顶部标题。
        canvas.text_elided(
            Rect::new(rect.origin.x + header_pad, y, header_w, 28.0),
            strings.settings_title,
            typography::font_size::TITLE_LARGE,
            Token::TEXT_PRIMARY,
        );
        y += 36.0;

        // 实时搜索框。
        if self.registry.search_enabled() {
            let search_rect = Rect::new(rect.origin.x + header_pad, y, header_w, 32.0);
            let search_focused = self.active_input == Some(CanvasInputTarget::Search);
            let border = if search_focused {
                Token::PRIMARY
            } else {
                Token::OUTLINE
            };
            canvas.outlined(search_rect, 4.0, Token::INPUT_BG, border, 1.0);
            canvas.icon(
                Rect::new(
                    search_rect.origin.x + 8.0,
                    search_rect.origin.y + 8.0,
                    16.0,
                    16.0,
                ),
                &IconSource::fluent(FluentIcon::Search),
                Token::TEXT_SECONDARY,
            );
            let (display_text, text_token) = if self.view_state.search_query.is_empty() {
                (strings.search_placeholder, Token::TEXT_SECONDARY)
            } else {
                (self.view_state.search_query.as_str(), Token::TEXT_PRIMARY)
            };
            canvas.text_elided(
                Rect::new(
                    search_rect.origin.x + 30.0,
                    search_rect.origin.y,
                    (header_w - 38.0).max(0.0),
                    32.0,
                ),
                display_text,
                typography::font_size::BODY,
                text_token,
            );
            self.router.register(
                search_rect,
                CanvasAction::FocusInput(CanvasInputTarget::Search),
            );
            y += 40.0;

            if self.view_state.search_dropdown_open
                && !self.view_state.search_query.trim().is_empty()
            {
                let hits = SettingsSearchIndex::search(
                    &self.registry,
                    &self.view_state.search_query,
                    locale,
                    6,
                );
                if hits.is_empty() {
                    canvas.text_elided(
                        Rect::new(rect.origin.x + header_pad + 4.0, y, header_w - 8.0, 22.0),
                        strings.search_no_results,
                        typography::font_size::CAPTION,
                        Token::TEXT_SECONDARY,
                    );
                    y += 28.0;
                } else {
                    for hit in hits {
                        let hit_rect = Rect::new(rect.origin.x + header_pad, y, header_w, 30.0);
                        let ctrl = self.router.control_state(hit_rect, false, false);
                        let fill = if ctrl.phase == PointerPhase::Hovered {
                            Token::NAV_HOVER
                        } else {
                            Token::CARD_BG
                        };
                        canvas.outlined(hit_rect, 4.0, fill, Token::CARD_BORDER, 1.0);
                        let label = format!("{} · {}", hit.title, hit.module_title);
                        canvas.text_elided(
                            Rect::new(
                                hit_rect.origin.x + 8.0,
                                hit_rect.origin.y,
                                (header_w - 16.0).max(0.0),
                                30.0,
                            ),
                            &label,
                            typography::font_size::CAPTION,
                            Token::TEXT_PRIMARY,
                        );
                        self.router.register(
                            hit_rect,
                            CanvasAction::NavigateSearchHit {
                                module_id: hit.module_id,
                                subpage_id: hit.subpage_id,
                                item_id: hit.item_id,
                            },
                        );
                        y += 34.0;
                    }
                    y += 4.0;
                }
            }
        }

        // 模块导航项列表（36px 项高 + 4px 间距 = 40px 节距，20px 分类图标）。
        let icon_size = typography::geometry::SETTINGS_NAV_ICON_SIZE;
        let icon_x_offset = 12.0;
        let label_x_offset = icon_x_offset + icon_size + typography::geometry::NAV_ICON_GAP;
        let modules = self.registry.modules().to_vec();
        for module in modules {
            let item_rect = Rect::new(rect.origin.x + nav_pad, y, nav_w, 36.0);
            if item_rect.origin.y > rect.max().y {
                break;
            }
            let selected = self.view_state.active_module == module.id;
            let ctrl = self.router.control_state(item_rect, selected, false);
            if selected {
                canvas.rect(item_rect, 4.0, Token::NAV_SELECTED);
                canvas.rect(
                    Rect::new(
                        item_rect.origin.x + 2.0,
                        item_rect.origin.y + 10.0,
                        3.0,
                        16.0,
                    ),
                    1.5,
                    Token::PRIMARY,
                );
            } else if ctrl.phase == PointerPhase::Hovered {
                canvas.rect(item_rect, 4.0, Token::NAV_HOVER);
            }
            if let unbound_widgets::WidgetIcon::Source(source) = &module.icon {
                let icon_y = item_rect.origin.y + (item_rect.size.y - icon_size) * 0.5;
                canvas.icon(
                    Rect::new(
                        item_rect.origin.x + icon_x_offset,
                        icon_y,
                        icon_size,
                        icon_size,
                    ),
                    source,
                    Token::TEXT_PRIMARY,
                );
            }
            canvas.text_elided(
                Rect::new(
                    item_rect.origin.x + label_x_offset,
                    item_rect.origin.y,
                    (nav_w - label_x_offset - 12.0).max(0.0),
                    36.0,
                ),
                module.title_for(locale),
                typography::font_size::BODY,
                Token::TEXT_PRIMARY,
            );
            self.router
                .register(item_rect, CanvasAction::NavigateModule(module.id));
            y += 40.0;
        }
    }

    /// 绘制右侧居中限宽阅读列内容区。
    fn draw_content(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        rect: Rect,
        locale: Locale,
        strings: &SettingsStrings,
        custom_drawer: &mut impl FnMut(&mut UiCanvas<'_>, Rect, &str, Option<&str>),
    ) {
        canvas.push_clip(rect);
        self.content_clip = Some(rect);

        let pad_x = 28.0_f32.min(rect.size.x * 0.08);
        let avail_w = (rect.size.x - pad_x * 2.0).max(0.0);
        let col_w = avail_w.min(typography::geometry::READABLE_FORM_MAX_WIDTH);
        let col_x = rect.origin.x + (rect.size.x - col_w) * 0.5;
        let start_y = rect.origin.y + 20.0 - self.scroll_y;
        let mut y = start_y;

        // 顶部页面标题或面包屑返回头。
        let active_module = self.view_state.active_module.clone();
        let active_desc = self.registry.find_module(&active_module).cloned();
        let title = active_desc
            .as_ref()
            .map(|d| d.title_for(locale).to_owned())
            .unwrap_or_else(|| active_module.id_str().to_owned());
        let subtitle = active_desc
            .as_ref()
            .map(|d| d.description_for(locale).to_owned())
            .unwrap_or_default();

        if self.view_state.subpage_stack.is_empty() {
            canvas.text_elided(
                Rect::new(col_x, y, col_w, 34.0),
                &title,
                typography::font_size::PAGE_TITLE,
                Token::TEXT_PRIMARY,
            );
            y += 36.0;
            if !subtitle.is_empty() {
                canvas.text_elided(
                    Rect::new(col_x, y, col_w, 20.0),
                    &subtitle,
                    typography::font_size::CAPTION,
                    Token::TEXT_SECONDARY,
                );
                y += 24.0;
            }
        } else {
            let back_rect = Rect::new(col_x, y, 76.0, 30.0);
            self.draw_button(
                canvas,
                back_rect,
                strings.back,
                false,
                CanvasAction::NavigateBack,
            );
            let crumb = format!("{title} > {}", self.view_state.subpage_stack.join(" > "));
            canvas.text_elided(
                Rect::new(col_x + 86.0, y, (col_w - 86.0).max(0.0), 30.0),
                &crumb,
                typography::font_size::TITLE_LARGE,
                Token::TEXT_PRIMARY,
            );
            y += 40.0;
        }

        y += 8.0;

        match active_module {
            SettingsModuleId::Builtin(builtin) => {
                match builtin {
                    BuiltinSettingsModule::Appearance => {
                        y = self.draw_appearance_content(canvas, col_x, y, col_w, strings);
                    }
                    BuiltinSettingsModule::Background => {
                        y = self.draw_background_content(canvas, col_x, y, col_w, strings);
                    }
                    BuiltinSettingsModule::Display => {
                        y = self.draw_display_content(canvas, col_x, y, col_w, strings);
                    }
                    BuiltinSettingsModule::Language => {
                        y = self.draw_language_content(canvas, col_x, y, col_w, strings);
                    }
                    BuiltinSettingsModule::Motion => {
                        y = self.draw_motion_content(canvas, col_x, y, col_w, strings);
                    }
                    BuiltinSettingsModule::Network => {
                        y = self.draw_network_content(canvas, col_x, y, col_w, strings);
                    }
                    BuiltinSettingsModule::Updates => {
                        y = self.draw_updates_content(canvas, col_x, y, col_w, strings);
                    }
                    BuiltinSettingsModule::PromptsAndBehavior => {
                        y = self.draw_prompts_and_behavior_content(
                            canvas, col_x, y, col_w, locale, strings,
                        );
                    }
                }
                y += 12.0;
                let reset_rect = Rect::new(col_x, y, 132.0, 30.0);
                self.draw_button(
                    canvas,
                    reset_rect,
                    strings.reset_module,
                    false,
                    CanvasAction::Emit(SettingsEvent::ResetRequested(Some(builtin))),
                );
                y += 44.0;
            }
            SettingsModuleId::Custom(custom_id) => {
                let body_rect = Rect::new(col_x, y, col_w, (rect.max().y - y).max(120.0));
                let subpage = self.view_state.current_subpage().map(str::to_owned);
                custom_drawer(canvas, body_rect, &custom_id, subpage.as_deref());
                y += body_rect.size.y;
            }
        }

        let content_height = (y - start_y) + 32.0;
        self.max_scroll_y = (content_height - rect.size.y).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll_y);

        self.content_clip = None;
        canvas.pop_clip();
    }

    /// 绘制外观模块内容。
    fn draw_appearance_content(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        mut y: f32,
        w: f32,
        strings: &SettingsStrings,
    ) -> f32 {
        y = self.draw_preview_card(canvas, x, y);

        // 主题模式选择行。
        y = self.draw_option_card(
            canvas,
            x,
            y,
            w,
            strings.theme_label,
            Some("appearance.theme"),
            &[
                (
                    strings.theme_system,
                    self.state.appearance.theme == ThemePreference::System,
                    CanvasAction::Emit(SettingsEvent::ThemeChanged(ThemePreference::System)),
                ),
                (
                    strings.theme_light,
                    self.state.appearance.theme == ThemePreference::Light,
                    CanvasAction::Emit(SettingsEvent::ThemeChanged(ThemePreference::Light)),
                ),
                (
                    strings.theme_dark,
                    self.state.appearance.theme == ThemePreference::Dark,
                    CanvasAction::Emit(SettingsEvent::ThemeChanged(ThemePreference::Dark)),
                ),
                (
                    strings.theme_high_contrast,
                    self.state.appearance.theme == ThemePreference::HighContrast,
                    CanvasAction::Emit(SettingsEvent::ThemeChanged(ThemePreference::HighContrast)),
                ),
            ],
        );

        // 表面材质选择行（Acrylic / Solid / Translucent / Flat）。
        y = self.draw_option_card(
            canvas,
            x,
            y,
            w,
            strings.surface_style_label,
            Some("appearance.surface_style"),
            &[
                (
                    strings.surface_style_acrylic,
                    self.state.appearance.surface_style == SurfaceStyle::Acrylic,
                    CanvasAction::Emit(SettingsEvent::SurfaceStyleChanged(SurfaceStyle::Acrylic)),
                ),
                (
                    strings.surface_style_solid,
                    self.state.appearance.surface_style == SurfaceStyle::Solid,
                    CanvasAction::Emit(SettingsEvent::SurfaceStyleChanged(SurfaceStyle::Solid)),
                ),
                (
                    strings.surface_style_translucent,
                    self.state.appearance.surface_style == SurfaceStyle::Translucent,
                    CanvasAction::Emit(SettingsEvent::SurfaceStyleChanged(
                        SurfaceStyle::Translucent,
                    )),
                ),
                (
                    strings.surface_style_flat,
                    self.state.appearance.surface_style == SurfaceStyle::Flat,
                    CanvasAction::Emit(SettingsEvent::SurfaceStyleChanged(SurfaceStyle::Flat)),
                ),
            ],
        );

        // 强调色区块：跟随系统 + 10 套 OKLCH 品牌色 + 48 色 Win11 色板 + 自定义 Hex。
        let accent_card_h = 336.0;
        let accent_card = Rect::new(x, y, w, accent_card_h);
        let (accent_border, accent_bw) = self.card_border_style(Some("appearance.accent"));
        canvas.outlined(accent_card, 4.0, Token::CARD_BG, accent_border, accent_bw);

        let mut ay = y + 12.0;
        let ax = x + 16.0;
        canvas.text_elided(
            Rect::new(ax, ay, 180.0, 28.0),
            strings.accent_label,
            typography::font_size::BODY,
            Token::TEXT_PRIMARY,
        );
        self.draw_button(
            canvas,
            Rect::new(ax + 190.0, ay, 124.0, 28.0),
            strings.accent_system,
            matches!(self.state.appearance.accent_mode, AccentMode::System),
            CanvasAction::Emit(SettingsEvent::AccentModeChanged(AccentMode::System)),
        );
        ay += 38.0;

        // 10 套 OKLCH 品牌色块。
        for (idx, brand) in AccentBrand::ALL.iter().enumerate() {
            let sx = ax + (idx as f32) * 34.0;
            if sx + 28.0 > x + w - 12.0 {
                break;
            }
            let swatch_rect = Rect::new(sx, ay, 28.0, 28.0);
            let selected = self.state.appearance.accent_mode == AccentMode::Brand(*brand);
            let ctrl = self.router.control_state(swatch_rect, selected, false);
            let desc = ColorSwatchDesc::new(swatch_rect, Token::accent_swatch(idx), "Brand")
                .selected(selected);
            canvas.widget(emit_color_swatch(9000 + idx as u64, &desc, ctrl));
            self.register_hit(
                swatch_rect,
                CanvasAction::Emit(SettingsEvent::AccentModeChanged(AccentMode::Brand(*brand))),
            );
        }
        ay += 40.0;

        // 48 色 Win11 强调色网格（8 列 × 6 行）。
        for (idx, &rgb) in WIN11_ACCENT_PALETTE.iter().enumerate() {
            let col = (idx % 8) as f32;
            let row = (idx / 8) as f32;
            let sw = Rect::new(ax + col * 32.0, ay + row * 32.0, 26.0, 26.0);
            let selected = self.state.appearance.accent_mode == AccentMode::Custom(rgb);
            let hovered =
                self.router.control_state(sw, selected, false).phase == PointerPhase::Hovered;
            draw_hex_swatch(canvas, sw, rgb, selected, hovered);
            self.register_hit(
                sw,
                CanvasAction::Emit(SettingsEvent::AccentModeChanged(AccentMode::Custom(rgb))),
            );
        }
        ay += 6.0 * 32.0 + 10.0;

        // 自定义 Hex 输入框 + Apply 按钮。
        let hex_rect = Rect::new(ax, ay, 140.0, 28.0);
        let hex_focused = self.active_input == Some(CanvasInputTarget::AccentHex);
        canvas.outlined(
            hex_rect,
            4.0,
            Token::INPUT_BG,
            if hex_focused {
                Token::PRIMARY
            } else {
                Token::OUTLINE
            },
            1.0,
        );
        let (hex_text, hex_tok) = if self.view_state.hex_input.is_empty() {
            ("#0078D4", Token::TEXT_SECONDARY)
        } else {
            (self.view_state.hex_input.as_str(), Token::TEXT_PRIMARY)
        };
        canvas.text_elided(
            Rect::new(hex_rect.origin.x + 8.0, hex_rect.origin.y, 124.0, 28.0),
            hex_text,
            typography::font_size::CAPTION,
            hex_tok,
        );
        self.register_hit(
            hex_rect,
            CanvasAction::FocusInput(CanvasInputTarget::AccentHex),
        );
        self.draw_button(
            canvas,
            Rect::new(ax + 148.0, ay, 72.0, 28.0),
            "Apply",
            true,
            CanvasAction::ApplyHexAccent,
        );
        y += accent_card_h + 8.0;

        // 标题栏强调色开关。
        y = self.draw_switch_card(
            canvas,
            x,
            y,
            w,
            strings.accent_title_bar_label,
            Some("appearance.title_bar_accent"),
            self.state.appearance.show_accent_on_title_bar,
            strings,
            CanvasAction::Emit(SettingsEvent::ShowAccentOnTitleBarChanged(
                !self.state.appearance.show_accent_on_title_bar,
            )),
        );

        // 圆角系统曲率预设、尺度与大尺寸实时超椭圆预览区块（宽屏并排，窄屏上下堆叠）。
        y = self.draw_corner_section(canvas, x, y, w, strings);
        y
    }

    /// 绘制背景模块内容。
    fn draw_background_content(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        mut y: f32,
        w: f32,
        strings: &SettingsStrings,
    ) -> f32 {
        y = self.draw_preview_card(canvas, x, y);

        let bg = self.state.background.clone();
        let make_mode = |mode: BackgroundMode| {
            let mut next = bg.clone();
            next.mode = mode;
            CanvasAction::Emit(SettingsEvent::BackgroundChanged(next))
        };
        y = self.draw_option_card(
            canvas,
            x,
            y,
            w,
            strings.background_mode_label,
            Some("background.mode"),
            &[
                (
                    strings.background_follow_desktop,
                    bg.mode == BackgroundMode::FollowDesktop,
                    make_mode(BackgroundMode::FollowDesktop),
                ),
                (
                    strings.background_picture,
                    bg.mode == BackgroundMode::Picture,
                    make_mode(BackgroundMode::Picture),
                ),
                (
                    strings.background_solid_color,
                    bg.mode == BackgroundMode::SolidColor,
                    make_mode(BackgroundMode::SolidColor),
                ),
                (
                    strings.background_slideshow,
                    bg.mode == BackgroundMode::Slideshow,
                    make_mode(BackgroundMode::Slideshow),
                ),
                (
                    strings.background_video,
                    bg.mode == BackgroundMode::Video,
                    make_mode(BackgroundMode::Video),
                ),
            ],
        );

        match bg.mode {
            BackgroundMode::FollowDesktop => {
                y = self.draw_backdrop_card(canvas, x, y, w, strings);
                if self.state.appearance.backdrop != BackdropPreferenceKind::None
                    && self.effective_theme_kind() != ThemeKind::HighContrast
                {
                    y = self.draw_backdrop_strength_card(canvas, x, y, w, strings);
                }
            }
            BackgroundMode::Video => {
                let row_rect = Rect::new(x, y, w, 52.0);
                let (vid_border, vid_bw) = self.card_border_style(Some("background.video"));
                canvas.outlined(row_rect, 4.0, Token::CARD_BG, vid_border, vid_bw);
                let current_video = bg
                    .video_path
                    .as_deref()
                    .unwrap_or(strings.background_no_video_selected);
                canvas.text_elided(
                    Rect::new(x + 16.0, y + 12.0, (w - 170.0).max(0.0), 28.0),
                    current_video,
                    typography::font_size::BODY,
                    Token::TEXT_PRIMARY,
                );
                self.draw_button(
                    canvas,
                    Rect::new(x + w - 144.0, y + 12.0, 128.0, 28.0),
                    strings.background_browse_video,
                    true,
                    CanvasAction::Emit(SettingsEvent::BrowseVideoRequested),
                );
                y += 60.0;
                y = self.draw_fit_card(canvas, x, y, w, strings);
                y = self.draw_blur_card(canvas, x, y, w, strings);
                y = self.draw_opacity_card(canvas, x, y, w, strings);
                y = self.draw_scrim_card(canvas, x, y, w, strings);
            }
            BackgroundMode::Picture => {
                let row_rect = Rect::new(x, y, w, 52.0);
                let (pic_border, pic_bw) = self.card_border_style(Some("background.picture"));
                canvas.outlined(row_rect, 4.0, Token::CARD_BG, pic_border, pic_bw);
                let current_pic = bg.picture_path.as_deref().unwrap_or("No picture selected");
                canvas.text_elided(
                    Rect::new(x + 16.0, y + 12.0, (w - 170.0).max(0.0), 28.0),
                    current_pic,
                    typography::font_size::BODY,
                    Token::TEXT_PRIMARY,
                );
                self.draw_button(
                    canvas,
                    Rect::new(x + w - 144.0, y + 12.0, 128.0, 28.0),
                    strings.background_browse_picture,
                    true,
                    CanvasAction::Emit(SettingsEvent::BrowsePictureRequested),
                );
                y += 60.0;
                y = self.draw_fit_card(canvas, x, y, w, strings);
                y = self.draw_blur_card(canvas, x, y, w, strings);
                y = self.draw_opacity_card(canvas, x, y, w, strings);
                y = self.draw_scrim_card(canvas, x, y, w, strings);
            }
            BackgroundMode::SolidColor => {
                let card_h = 160.0;
                let card_rect = Rect::new(x, y, w, card_h);
                canvas.outlined(card_rect, 4.0, Token::CARD_BG, Token::CARD_BORDER, 1.0);
                let ax = x + 16.0;
                let ay = y + 12.0;
                for (idx, &rgb) in WIN11_SOLID_BACKGROUND_PALETTE.iter().enumerate() {
                    let col = (idx % 8) as f32;
                    let row = (idx / 8) as f32;
                    let sw = Rect::new(ax + col * 32.0, ay + row * 32.0, 26.0, 26.0);
                    let selected = bg.solid_color == rgb;
                    let hovered = self.router.control_state(sw, selected, false).phase
                        == PointerPhase::Hovered;
                    draw_hex_swatch(canvas, sw, rgb, selected, hovered);
                    let mut next = bg.clone();
                    next.mode = BackgroundMode::SolidColor;
                    next.solid_color = rgb;
                    self.register_hit(
                        sw,
                        CanvasAction::Emit(SettingsEvent::BackgroundChanged(next)),
                    );
                }
                let hex_y = ay + 3.0 * 32.0 + 10.0;
                let hex_rect = Rect::new(ax, hex_y, 140.0, 28.0);
                let hex_focused = self.active_input == Some(CanvasInputTarget::BackgroundHex);
                canvas.outlined(
                    hex_rect,
                    4.0,
                    Token::INPUT_BG,
                    if hex_focused {
                        Token::PRIMARY
                    } else {
                        Token::OUTLINE
                    },
                    1.0,
                );
                let current_hex = format_hex_rgb(bg.solid_color);
                let (hex_text, hex_tok) = if self.view_state.hex_input.is_empty() {
                    (current_hex.as_str(), Token::TEXT_SECONDARY)
                } else {
                    (self.view_state.hex_input.as_str(), Token::TEXT_PRIMARY)
                };
                canvas.text_elided(
                    Rect::new(hex_rect.origin.x + 8.0, hex_rect.origin.y, 124.0, 28.0),
                    hex_text,
                    typography::font_size::CAPTION,
                    hex_tok,
                );
                self.register_hit(
                    hex_rect,
                    CanvasAction::FocusInput(CanvasInputTarget::BackgroundHex),
                );
                self.draw_button(
                    canvas,
                    Rect::new(ax + 148.0, hex_y, 72.0, 28.0),
                    "Apply",
                    true,
                    CanvasAction::ApplyHexBackground,
                );
                y += card_h + 8.0;
            }
            BackgroundMode::Slideshow => {
                let row_rect = Rect::new(x, y, w, 52.0);
                canvas.outlined(row_rect, 4.0, Token::CARD_BG, Token::CARD_BORDER, 1.0);
                let folder = bg
                    .slideshow_folder
                    .as_deref()
                    .unwrap_or("No album folder selected");
                canvas.text_elided(
                    Rect::new(x + 16.0, y + 12.0, (w - 170.0).max(0.0), 28.0),
                    folder,
                    typography::font_size::BODY,
                    Token::TEXT_PRIMARY,
                );
                self.draw_button(
                    canvas,
                    Rect::new(x + w - 144.0, y + 12.0, 128.0, 28.0),
                    strings.background_browse_folder,
                    true,
                    CanvasAction::Emit(SettingsEvent::BrowseSlideshowFolderRequested),
                );
                y += 60.0;

                let intervals: Vec<(&str, bool, CanvasAction)> = SLIDESHOW_INTERVAL_PRESETS
                    .iter()
                    .map(|&(secs, label)| {
                        let mut next = bg.clone();
                        next.slideshow_interval_secs = secs;
                        (
                            label,
                            bg.slideshow_interval_secs == secs,
                            CanvasAction::Emit(SettingsEvent::BackgroundChanged(next)),
                        )
                    })
                    .collect();
                y = self.draw_option_card(
                    canvas,
                    x,
                    y,
                    w,
                    strings.background_slideshow_interval_label,
                    None,
                    &intervals,
                );

                let mut next_shuffle = bg.clone();
                next_shuffle.slideshow_shuffle = !bg.slideshow_shuffle;
                y = self.draw_switch_card(
                    canvas,
                    x,
                    y,
                    w,
                    strings.background_slideshow_shuffle_label,
                    None,
                    bg.slideshow_shuffle,
                    strings,
                    CanvasAction::Emit(SettingsEvent::BackgroundChanged(next_shuffle)),
                );
                y = self.draw_fit_card(canvas, x, y, w, strings);
                y = self.draw_blur_card(canvas, x, y, w, strings);
                y = self.draw_opacity_card(canvas, x, y, w, strings);
                y = self.draw_scrim_card(canvas, x, y, w, strings);
            }
        }
        y
    }

    /// 绘制背景契合方式卡片。
    fn draw_fit_card(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        y: f32,
        w: f32,
        strings: &SettingsStrings,
    ) -> f32 {
        let bg = self.state.background.clone();
        let mk = |fit: BackgroundFit| {
            let mut next = bg.clone();
            next.fit = fit;
            CanvasAction::Emit(SettingsEvent::BackgroundChanged(next))
        };
        self.draw_option_card(
            canvas,
            x,
            y,
            w,
            strings.background_fit_label,
            Some("background.fit"),
            &[
                (
                    strings.background_fit_fill,
                    bg.fit == BackgroundFit::Fill,
                    mk(BackgroundFit::Fill),
                ),
                (
                    strings.background_fit_fit,
                    bg.fit == BackgroundFit::Fit,
                    mk(BackgroundFit::Fit),
                ),
                (
                    strings.background_fit_stretch,
                    bg.fit == BackgroundFit::Stretch,
                    mk(BackgroundFit::Stretch),
                ),
                (
                    strings.background_fit_tile,
                    bg.fit == BackgroundFit::Tile,
                    mk(BackgroundFit::Tile),
                ),
                (
                    strings.background_fit_center,
                    bg.fit == BackgroundFit::Center,
                    mk(BackgroundFit::Center),
                ),
                (
                    strings.background_fit_span,
                    bg.fit == BackgroundFit::Span,
                    mk(BackgroundFit::Span),
                ),
            ],
        )
    }

    /// 绘制跟随桌面模式下的窗口后景材质卡片（ADR-0091）。
    fn draw_backdrop_card(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        y: f32,
        w: f32,
        strings: &SettingsStrings,
    ) -> f32 {
        self.draw_option_card(
            canvas,
            x,
            y,
            w,
            strings.backdrop_label,
            Some("appearance.backdrop"),
            &[
                (
                    strings.backdrop_mica,
                    self.state.appearance.backdrop == BackdropPreferenceKind::Mica,
                    CanvasAction::Emit(SettingsEvent::BackdropChanged(
                        BackdropPreferenceKind::Mica,
                    )),
                ),
                (
                    strings.backdrop_tabbed,
                    self.state.appearance.backdrop == BackdropPreferenceKind::Tabbed,
                    CanvasAction::Emit(SettingsEvent::BackdropChanged(
                        BackdropPreferenceKind::Tabbed,
                    )),
                ),
                (
                    strings.backdrop_acrylic,
                    self.state.appearance.backdrop == BackdropPreferenceKind::Acrylic,
                    CanvasAction::Emit(SettingsEvent::BackdropChanged(
                        BackdropPreferenceKind::Acrylic,
                    )),
                ),
                (
                    strings.backdrop_none,
                    self.state.appearance.backdrop == BackdropPreferenceKind::None,
                    CanvasAction::Emit(SettingsEvent::BackdropChanged(
                        BackdropPreferenceKind::None,
                    )),
                ),
            ],
        )
    }

    /// 绘制跟随桌面模式下非 `None` 后景材质的后景效果强度滑块卡片（`0%–100%`，步进 `0.01`）。
    fn draw_backdrop_strength_card(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        y: f32,
        w: f32,
        strings: &SettingsStrings,
    ) -> f32 {
        let strength = self.state.appearance.effective_backdrop_strength();
        self.view_state.backdrop_strength_input = strength;
        let pct = (strength * 100.0).round().clamp(0.0, 100.0) as u32;
        let pct_label = format!("{pct}%");

        let card_h = 58.0;
        let card = Rect::new(x, y, w, card_h);
        let (border, border_w) = self.card_border_style(Some("appearance.backdrop_strength"));
        canvas.outlined(card, 4.0, Token::CARD_BG, border, border_w);

        let slider_w = 180.0_f32.min((w - 196.0).max(96.0));
        let pct_w = 44.0;
        let right_block_w = slider_w + pct_w + 12.0;
        let text_w = (w - right_block_w - 32.0).max(0.0);

        canvas.text_elided(
            Rect::new(x + 16.0, y + 10.0, text_w, 20.0),
            strings.backdrop_strength_label,
            typography::font_size::BODY,
            Token::TEXT_PRIMARY,
        );
        canvas.text_elided(
            Rect::new(x + 16.0, y + 31.0, text_w, 18.0),
            strings.backdrop_strength_description,
            typography::font_size::CAPTION,
            Token::TEXT_SECONDARY,
        );

        let slider_x = x + w - 16.0 - slider_w;
        let slider_y = y + (card_h - 32.0) * 0.5;
        let pct_rect = Rect::new(slider_x - pct_w - 8.0, slider_y, pct_w, 32.0);
        canvas.text_elided(
            pct_rect,
            &pct_label,
            typography::font_size::BODY,
            Token::TEXT_SECONDARY,
        );

        let slider_rect = Rect::new(slider_x, slider_y, slider_w, 32.0);
        let mut ctrl = self.router.control_state(slider_rect, false, false);
        if self.active_slider_drag.is_some() {
            self.active_slider_drag = Some(slider_rect);
            ctrl.phase = PointerPhase::Pressed;
        }
        let slider_desc = SliderDesc::new(slider_rect, "", strength, 0.0, 1.0).with_step(0.01);
        let node_id = self.alloc_node_id();
        canvas.emit_widget(node_id, &slider_desc, slider_rect, ctrl, &strength);
        self.register_hit(
            slider_rect,
            CanvasAction::SetBackdropStrengthTrack(slider_rect),
        );
        y + card_h + 8.0
    }

    /// 绘制自定义媒体背景模糊强度卡片（默认 `0%` 清晰直出）。
    fn draw_blur_card(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        y: f32,
        w: f32,
        strings: &SettingsStrings,
    ) -> f32 {
        let bg = self.state.background.clone();
        let labels = ["0%", "25%", "50%", "75%", "100%"];
        let options: Vec<(&str, bool, CanvasAction)> = BG_BLUR_PRESETS
            .iter()
            .zip(labels)
            .map(|(&val, label)| {
                let mut next = bg.clone();
                next.blur_strength = val;
                (
                    label,
                    (bg.clamped_blur_strength() - val).abs() < 0.03,
                    CanvasAction::Emit(SettingsEvent::BackgroundChanged(next)),
                )
            })
            .collect();
        self.draw_option_card(
            canvas,
            x,
            y,
            w,
            strings.background_blur_label,
            Some("background.blur"),
            &options,
        )
    }

    /// 绘制背景不透明度卡片。
    fn draw_opacity_card(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        y: f32,
        w: f32,
        strings: &SettingsStrings,
    ) -> f32 {
        let bg = self.state.background.clone();
        let labels = ["40%", "60%", "80%", "100%"];
        let options: Vec<(&str, bool, CanvasAction)> = BG_OPACITY_PRESETS
            .iter()
            .zip(labels)
            .map(|(&val, label)| {
                let mut next = bg.clone();
                next.opacity = val;
                (
                    label,
                    (bg.clamped_opacity() - val).abs() < 0.03,
                    CanvasAction::Emit(SettingsEvent::BackgroundChanged(next)),
                )
            })
            .collect();
        self.draw_option_card(
            canvas,
            x,
            y,
            w,
            strings.background_opacity_label,
            Some("background.scrim"),
            &options,
        )
    }

    /// 绘制可读性薄纱强度卡片。
    fn draw_scrim_card(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        y: f32,
        w: f32,
        strings: &SettingsStrings,
    ) -> f32 {
        let bg = self.state.background.clone();
        let labels = ["25%", "55%", "75%", "90%"];
        let options: Vec<(&str, bool, CanvasAction)> = BG_SCRIM_PRESETS
            .iter()
            .zip(labels)
            .map(|(&val, label)| {
                let mut next = bg.clone();
                next.scrim_strength = val;
                (
                    label,
                    (bg.clamped_scrim_strength() - val).abs() < 0.03,
                    CanvasAction::Emit(SettingsEvent::BackgroundChanged(next)),
                )
            })
            .collect();
        self.draw_option_card(
            canvas,
            x,
            y,
            w,
            strings.background_scrim_label,
            Some("background.scrim"),
            &options,
        )
    }

    /// 绘制显示与字体模块内容。
    fn draw_display_content(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        mut y: f32,
        w: f32,
        strings: &SettingsStrings,
    ) -> f32 {
        let current = self.state.display.clamped_ui_scale();
        let step_down = {
            let s = step_ui_scale(current, -1);
            if (s - current).abs() < 1e-4 {
                (current - 0.25).clamp(MIN_APP_ZOOM, MAX_APP_ZOOM)
            } else {
                s
            }
        };
        let step_up = {
            let s = step_ui_scale(current, 1);
            if (s - current).abs() < 1e-4 {
                (current + 0.25).clamp(MIN_APP_ZOOM, MAX_APP_ZOOM)
            } else {
                s
            }
        };
        let scale_labels = ["75%", "100%", "125%", "150%", "200%"];
        let mut scale_opts = vec![(
            "-",
            false,
            CanvasAction::Emit(SettingsEvent::UiScaleChanged(step_down)),
        )];
        for (&val, label) in UI_SCALE_PRESETS.iter().zip(scale_labels) {
            scale_opts.push((
                label,
                (current - val).abs() < 0.01,
                CanvasAction::Emit(SettingsEvent::UiScaleChanged(val)),
            ));
        }
        scale_opts.push((
            "+",
            false,
            CanvasAction::Emit(SettingsEvent::UiScaleChanged(step_up)),
        ));
        y = self.draw_option_card(
            canvas,
            x,
            y,
            w,
            strings.ui_scale_label,
            Some("display.ui_scale"),
            &scale_opts,
        );

        let font = self.state.display.font.clone();
        let ui_font_opts: Vec<(&str, bool, CanvasAction)> = UI_FONT_PRESETS
            .iter()
            .map(|&preset| {
                let mut next = font.clone();
                next.ui_font_family = preset.map(str::to_owned);
                (
                    preset.unwrap_or(strings.system_default),
                    font.ui_font_family.as_deref() == preset,
                    CanvasAction::Emit(SettingsEvent::FontChanged(next)),
                )
            })
            .collect();
        y = self.draw_option_card(
            canvas,
            x,
            y,
            w,
            strings.ui_font_label,
            Some("display.ui_font"),
            &ui_font_opts,
        );

        let mono_font_opts: Vec<(&str, bool, CanvasAction)> = MONO_FONT_PRESETS
            .iter()
            .map(|&preset| {
                let mut next = font.clone();
                next.mono_font_family = preset.map(str::to_owned);
                (
                    preset.unwrap_or(strings.system_default),
                    font.mono_font_family.as_deref() == preset,
                    CanvasAction::Emit(SettingsEvent::FontChanged(next)),
                )
            })
            .collect();
        y = self.draw_option_card(
            canvas,
            x,
            y,
            w,
            strings.mono_font_label,
            Some("display.mono_font"),
            &mono_font_opts,
        );

        let fscale_labels = ["0.75x", "0.90x", "1.00x", "1.15x", "1.25x", "1.50x"];
        let fscale_opts: Vec<(&str, bool, CanvasAction)> = FONT_SCALE_PRESETS
            .iter()
            .zip(fscale_labels)
            .map(|(&val, label)| {
                let next = FontSettings {
                    font_scale: val,
                    ..font.clone()
                };
                (
                    label,
                    (font.clamped_scale() - val).abs() < 0.02,
                    CanvasAction::Emit(SettingsEvent::FontChanged(next)),
                )
            })
            .collect();
        y = self.draw_option_card(
            canvas,
            x,
            y,
            w,
            strings.font_scale_label,
            Some("display.font_scale"),
            &fscale_opts,
        );
        y
    }

    /// 绘制语言与区域模块内容（开放遍历 `registry.locales()`）。
    fn draw_language_content(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        mut y: f32,
        w: f32,
        _strings: &SettingsStrings,
    ) -> f32 {
        let locales = self.registry.locales().to_vec();
        for option in locales {
            let active = self.state.language.locale_tag == option.tag;
            let card_rect = Rect::new(x, y, w, 56.0);
            let ctrl = self.router.control_state(card_rect, active, false);
            let highlighted = active && self.is_highlighted("language.locale");
            let (border, border_w) = if highlighted {
                (Token::PRIMARY, 2.0)
            } else if active {
                (Token::PRIMARY, 1.0)
            } else {
                (Token::CARD_BORDER, 1.0)
            };
            let fill = if ctrl.phase == PointerPhase::Hovered {
                Token::HOVER
            } else {
                Token::CARD_BG
            };
            canvas.outlined(card_rect, 4.0, fill, border, border_w);
            canvas.icon(
                Rect::new(x + 16.0, y + 20.0, 16.0, 16.0),
                &IconSource::fluent(FluentIcon::Globe),
                Token::TEXT_PRIMARY,
            );
            canvas.text_elided(
                Rect::new(x + 44.0, y + 8.0, (w - 140.0).max(0.0), 20.0),
                &option.native_name,
                typography::font_size::BODY,
                Token::TEXT_PRIMARY,
            );
            let sub = match option.subtitle.as_deref() {
                Some(s) if !s.is_empty() => format!("{} · {s}", option.english_name),
                _ => option.english_name.clone(),
            };
            canvas.text_elided(
                Rect::new(x + 44.0, y + 30.0, (w - 140.0).max(0.0), 18.0),
                &sub,
                typography::font_size::CAPTION,
                Token::TEXT_SECONDARY,
            );
            if active {
                canvas.icon(
                    Rect::new(x + w - 34.0, y + 20.0, 16.0, 16.0),
                    &IconSource::fluent(FluentIcon::Check),
                    Token::PRIMARY,
                );
            }
            self.register_hit(
                card_rect,
                CanvasAction::Emit(SettingsEvent::LocaleChanged(option.tag)),
            );
            y += 62.0;
        }
        y
    }

    /// 绘制动效与辅助模块内容。
    fn draw_motion_content(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        mut y: f32,
        w: f32,
        strings: &SettingsStrings,
    ) -> f32 {
        let motion = self.state.motion.clone();
        let speed_labels = ["0.0x Off", "0.5x", "1.0x", "1.5x", "2.0x"];
        let speed_opts: Vec<(&str, bool, CanvasAction)> = ANIMATION_SPEED_PRESETS
            .iter()
            .zip(speed_labels)
            .map(|(&val, label)| {
                let next = MotionSettings {
                    animation_speed: val,
                    ..motion.clone()
                };
                (
                    label,
                    (motion.animation_speed - val).abs() < 0.05,
                    CanvasAction::Emit(SettingsEvent::MotionChanged(next)),
                )
            })
            .collect();
        y = self.draw_option_card(
            canvas,
            x,
            y,
            w,
            strings.animation_speed_label,
            Some("motion.animation_speed"),
            &speed_opts,
        );

        let mk_rm = |mode: ReducedMotionMode| {
            let next = MotionSettings {
                reduced_motion: mode,
                ..motion.clone()
            };
            CanvasAction::Emit(SettingsEvent::MotionChanged(next))
        };
        y = self.draw_option_card(
            canvas,
            x,
            y,
            w,
            strings.reduced_motion_label,
            Some("motion.reduced_motion"),
            &[
                (
                    strings.reduced_motion_system,
                    motion.reduced_motion == ReducedMotionMode::FollowSystem,
                    mk_rm(ReducedMotionMode::FollowSystem),
                ),
                (
                    strings.reduced_motion_on,
                    motion.reduced_motion == ReducedMotionMode::AlwaysOn,
                    mk_rm(ReducedMotionMode::AlwaysOn),
                ),
                (
                    strings.reduced_motion_off,
                    motion.reduced_motion == ReducedMotionMode::AlwaysOff,
                    mk_rm(ReducedMotionMode::AlwaysOff),
                ),
            ],
        );

        let next_smooth = MotionSettings {
            smooth_scrolling: !motion.smooth_scrolling,
            ..motion
        };
        y = self.draw_switch_card(
            canvas,
            x,
            y,
            w,
            strings.smooth_scrolling_label,
            Some("motion.smooth_scrolling"),
            self.state.motion.smooth_scrolling,
            strings,
            CanvasAction::Emit(SettingsEvent::MotionChanged(next_smooth)),
        );
        y
    }

    /// 构建顶部实时 Win11 设置预览卡描述（严格传递真实模式、后景偏好与模糊强度）。
    fn build_preview_card_desc(&self) -> SettingsPreviewCardDesc {
        SettingsPreviewCardDesc::new(
            self.effective_theme_kind(),
            self.state.resolve_accent_color(self.system_accent),
        )
        .with_background_mode(self.state.background.mode)
        .with_solid_color(Color::from_hex(self.state.background.solid_color))
        .with_transparency(self.system_transparency_enabled)
        .with_surface_style(self.state.appearance.surface_style)
        .with_backdrop_kind(self.state.appearance.backdrop)
        .with_blur_strength(self.state.background.clamped_blur_strength())
        .with_scrim_strength(self.state.background.clamped_scrim_strength())
    }

    /// 绘制顶部实时 Win11 设置预览卡。
    fn draw_preview_card(&self, canvas: &mut UiCanvas<'_>, x: f32, y: f32) -> f32 {
        let preview_desc = self.build_preview_card_desc();
        let size = preview_desc.effective_size();
        let preview_rect = Rect::new(x, y, size.x, size.y);
        canvas.widget(emit_settings_preview_card(&preview_desc, preview_rect));
        y + size.y + 14.0
    }

    /// 构建圆角系统大尺寸实时预览描述符（相对深度归零以在 `UiCanvas::widget` 保留层序）。
    fn build_corner_preview_desc(&self, width: f32, height: f32) -> CornerPreviewDesc {
        CornerPreviewDesc::new(self.state.appearance.corner)
            .with_size(width, height)
            .with_z(0)
    }

    /// 绘制圆角预设、圆角尺度与实时超椭圆预览区块（宽屏 `>= 640px` 左右并排，窄屏上下堆叠）。
    fn draw_corner_section(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        y: f32,
        w: f32,
        strings: &SettingsStrings,
    ) -> f32 {
        let side_by_side = w >= CORNER_PREVIEW_STACK_BREAKPOINT;
        let (controls_w, preview_x, preview_w) = if side_by_side {
            let panel_w = (CORNER_PREVIEW_WIDTH + CORNER_PREVIEW_CARD_PAD * 2.0)
                .min((w - CORNER_PREVIEW_COLUMN_GAP) * 0.44)
                .max(220.0);
            let left_w = (w - CORNER_PREVIEW_COLUMN_GAP - panel_w).max(0.0);
            (left_w, x + left_w + CORNER_PREVIEW_COLUMN_GAP, panel_w)
        } else {
            (w, x, w)
        };

        let mut left_y = self.draw_option_card(
            canvas,
            x,
            y,
            controls_w,
            strings.corner_label,
            Some("appearance.corner_system"),
            &[
                (
                    strings.corner_preset_sharp,
                    self.state.appearance.corner.preset == CornerPreset::Sharp,
                    CanvasAction::Emit(SettingsEvent::CornerPresetChanged(CornerPreset::Sharp)),
                ),
                (
                    strings.corner_preset_css_round,
                    self.state.appearance.corner.preset == CornerPreset::CssRound,
                    CanvasAction::Emit(SettingsEvent::CornerPresetChanged(CornerPreset::CssRound)),
                ),
                (
                    strings.corner_preset_xiaomi,
                    self.state.appearance.corner.preset == CornerPreset::XiaomiAlive,
                    CanvasAction::Emit(SettingsEvent::CornerPresetChanged(
                        CornerPreset::XiaomiAlive,
                    )),
                ),
                (
                    strings.corner_preset_ios,
                    self.state.appearance.corner.preset == CornerPreset::IosSquircle,
                    CanvasAction::Emit(SettingsEvent::CornerPresetChanged(
                        CornerPreset::IosSquircle,
                    )),
                ),
                (
                    strings.corner_preset_custom,
                    self.state.appearance.corner.preset == CornerPreset::Custom,
                    CanvasAction::Emit(SettingsEvent::CornerPresetChanged(CornerPreset::Custom)),
                ),
            ],
        );

        left_y = self.draw_option_card(
            canvas,
            x,
            left_y,
            controls_w,
            strings.corner_radius_scale_label,
            Some("appearance.corner_system"),
            &[
                (
                    strings.corner_scale_none,
                    self.state.appearance.corner.radius_scale == CornerRadiusScale::None,
                    CanvasAction::Emit(SettingsEvent::CornerRadiusScaleChanged(
                        CornerRadiusScale::None,
                    )),
                ),
                (
                    strings.corner_scale_compact,
                    self.state.appearance.corner.radius_scale == CornerRadiusScale::Compact,
                    CanvasAction::Emit(SettingsEvent::CornerRadiusScaleChanged(
                        CornerRadiusScale::Compact,
                    )),
                ),
                (
                    strings.corner_scale_standard,
                    self.state.appearance.corner.radius_scale == CornerRadiusScale::Standard,
                    CanvasAction::Emit(SettingsEvent::CornerRadiusScaleChanged(
                        CornerRadiusScale::Standard,
                    )),
                ),
                (
                    strings.corner_scale_generous,
                    self.state.appearance.corner.radius_scale == CornerRadiusScale::Generous,
                    CanvasAction::Emit(SettingsEvent::CornerRadiusScaleChanged(
                        CornerRadiusScale::Generous,
                    )),
                ),
            ],
        );

        if side_by_side {
            let right_y = self.draw_corner_preview_card(canvas, preview_x, y, preview_w, strings);
            left_y.max(right_y)
        } else {
            self.draw_corner_preview_card(canvas, preview_x, left_y, preview_w, strings)
        }
    }

    /// 绘制大尺寸实时圆角预览卡片（复用 `emit_corner_preview` 与双语实时参数读数）。
    fn draw_corner_preview_card(
        &self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        y: f32,
        w: f32,
        strings: &SettingsStrings,
    ) -> f32 {
        if !w.is_finite() || w <= 1.0 {
            return y;
        }

        let pad = CORNER_PREVIEW_CARD_PAD.min(w * 0.2);
        let inner_w = (w - pad * 2.0).max(0.0);
        let canvas_w = inner_w.min(CORNER_PREVIEW_MAX_CANVAS_WIDTH);
        let aspect = CORNER_PREVIEW_HEIGHT / CORNER_PREVIEW_WIDTH;
        let canvas_h = if canvas_w < CORNER_PREVIEW_WIDTH {
            (canvas_w * aspect).clamp(112.0, CORNER_PREVIEW_HEIGHT)
        } else {
            CORNER_PREVIEW_HEIGHT
        };

        let readout_gap = 8.0;
        let primary_line_h = 18.0;
        let secondary_line_h = 16.0;
        let line_gap = 2.0;
        let card_h =
            pad + canvas_h + readout_gap + primary_line_h + line_gap + secondary_line_h + pad;

        let card_rect = Rect::new(x, y, w, card_h);
        let (border, border_w) = self.card_border_style(Some("appearance.corner_system"));
        canvas.outlined(card_rect, 4.0, Token::CARD_BG, border, border_w);

        let desc = self.build_corner_preview_desc(canvas_w, canvas_h);
        let canvas_x = x + pad + (inner_w - canvas_w) * 0.5;
        let preview_rect = Rect::new(canvas_x, y + pad, canvas_w, canvas_h);
        canvas.widget(emit_corner_preview(&desc, preview_rect));

        let shows_css_ref = desc.shows_css_reference_for_rect(preview_rect);
        let (primary, secondary) =
            format_corner_preview_readout(self.state.appearance.corner, shows_css_ref, strings);

        let text_x = x + pad;
        let primary_y = preview_rect.max().y + readout_gap;
        canvas.text_elided(
            Rect::new(text_x, primary_y, inner_w, primary_line_h),
            &primary,
            typography::font_size::CAPTION,
            Token::TEXT_PRIMARY,
        );
        canvas.text_elided(
            Rect::new(
                text_x,
                primary_y + primary_line_h + line_gap,
                inner_w,
                secondary_line_h,
            ),
            secondary,
            typography::font_size::CAPTION,
            Token::TEXT_SECONDARY,
        );

        y + card_h + 8.0
    }

    /// 判断指定设置项 ID 是否命中当前搜索定位高亮。
    fn is_highlighted(&self, item_id: &str) -> bool {
        self.view_state.highlighted_item_id.as_deref() == Some(item_id)
    }

    /// 按是否命中搜索高亮返回卡片边框令牌与描边线宽。
    fn card_border_style(&self, item_id: Option<&str>) -> (Token, f32) {
        if item_id.is_some_and(|id| self.is_highlighted(id)) {
            (Token::PRIMARY, 2.0)
        } else {
            (Token::CARD_BORDER, 1.0)
        }
    }

    /// 分配本帧唯一的画布控件节点 ID，避免同帧多个开关或按钮碰撞。
    fn alloc_node_id(&mut self) -> u64 {
        let id = self.next_widget_node_id;
        self.next_widget_node_id = self.next_widget_node_id.saturating_add(1);
        id
    }

    /// 在当前内容裁剪区内登记交互热区；完全滚出可见视口时跳过注册以杜绝幽灵命中。
    fn register_hit(&mut self, rect: Rect, action: CanvasAction) {
        let target = match self.content_clip {
            Some(clip) => {
                let visible = rect.intersect(&clip);
                if visible.size.x <= 0.0 || visible.size.y <= 0.0 {
                    return;
                }
                visible
            }
            None => rect,
        };
        self.router.register(target, action);
    }

    /// 绘制带标题与自动换行分段按钮组的设置卡片。
    #[allow(clippy::too_many_arguments)]
    /// 绘制网络模块摘要内容（完整表单请优先使用 `ViewBuilder::settings_system`）。
    fn draw_network_content(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        mut y: f32,
        w: f32,
        strings: &SettingsStrings,
    ) -> f32 {
        y = self.draw_option_card(
            canvas,
            x,
            y,
            w,
            strings.network_profile_label,
            Some("network.profile_mode"),
            &[
                (
                    strings.network_profile_shared,
                    self.state.network.profile_mode == unbound_settings::NetworkProfileMode::Shared,
                    CanvasAction::Emit(SettingsEvent::NetworkProfileModeChanged(
                        unbound_settings::NetworkProfileMode::Shared,
                    )),
                ),
                (
                    strings.network_profile_override,
                    self.state.network.profile_mode
                        == unbound_settings::NetworkProfileMode::AppOverride,
                    CanvasAction::Emit(SettingsEvent::NetworkProfileModeChanged(
                        unbound_settings::NetworkProfileMode::AppOverride,
                    )),
                ),
            ],
        );
        y
    }

    /// 绘制更新模块摘要内容（完整 Hero 与变更日志请优先使用 `ViewBuilder::settings_system`）。
    fn draw_updates_content(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        mut y: f32,
        w: f32,
        strings: &SettingsStrings,
    ) -> f32 {
        y = self.draw_option_card(
            canvas,
            x,
            y,
            w,
            strings.updates_title,
            Some("updates.check"),
            &[(
                strings.updates_btn_check,
                false,
                CanvasAction::Emit(SettingsEvent::UpdateCheckRequested),
            )],
        );
        y
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_option_card(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        y: f32,
        w: f32,
        title: &str,
        item_id: Option<&str>,
        options: &[(&str, bool, CanvasAction)],
    ) -> f32 {
        let inner_w = (w - 32.0).max(44.0);
        let btn_h = 28.0;
        let gap_x = 6.0;
        let gap_y = 6.0;
        let start_x = x + 16.0;
        let max_x = start_x + inner_w;

        // 预先排布按钮位置以支持窄屏自动换行，绝不静默截断尾部选项。
        let mut placements: Vec<(Rect, usize)> = Vec::with_capacity(options.len());
        let mut bx = start_x;
        let mut by = y + 38.0;
        let mut row_count = 1usize;
        for (idx, (label, _, _)) in options.iter().enumerate() {
            let est_w = estimate_option_button_width(label).min(inner_w);
            if bx > start_x && bx + est_w > max_x {
                bx = start_x;
                by += btn_h + gap_y;
                row_count += 1;
            }
            placements.push((Rect::new(bx, by, est_w, btn_h), idx));
            bx += est_w + gap_x;
        }

        let card_h = 38.0
            + (row_count as f32) * btn_h
            + ((row_count.saturating_sub(1)) as f32) * gap_y
            + 12.0;
        let card = Rect::new(x, y, w, card_h);
        let (border, border_w) = self.card_border_style(item_id);
        canvas.outlined(card, 4.0, Token::CARD_BG, border, border_w);
        canvas.text_elided(
            Rect::new(x + 16.0, y + 10.0, (w - 32.0).max(0.0), 20.0),
            title,
            typography::font_size::BODY,
            Token::TEXT_PRIMARY,
        );

        for (btn_rect, idx) in placements {
            let (label, active, action) = &options[idx];
            self.draw_button(canvas, btn_rect, label, *active, action.clone());
        }
        y + card_h + 8.0
    }

    /// 绘制「提示与行为」内置模块内容（已记忆弹窗决策通用列表 + 窗口与调试行为）。
    fn draw_prompts_and_behavior_content(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        mut y: f32,
        w: f32,
        locale: Locale,
        strings: &SettingsStrings,
    ) -> f32 {
        let prompt_reg = self.registry.prompt_decisions().clone();
        let generic_entries = self
            .state
            .prompts_and_behavior
            .prompt_decisions
            .generic_list_entries(&prompt_reg);

        // 分节 1：已记忆弹窗决策（仅展示通用列表与未注册残留旧键，绝不含 DedicatedControl 项）。
        let header_title = format!(
            "{} ({})",
            strings.prompts_section_remembered_title,
            generic_entries.len()
        );
        canvas.text_elided(
            Rect::new(x, y, (w - 148.0).max(0.0), 28.0),
            &header_title,
            typography::font_size::BODY_STRONG,
            Token::TEXT_PRIMARY,
        );
        if !generic_entries.is_empty() {
            let prompt_ids: Vec<String> = generic_entries
                .iter()
                .map(|rec| rec.prompt_id.clone())
                .collect();
            self.draw_button(
                canvas,
                Rect::new(x + w - 140.0, y, 140.0, 28.0),
                strings.prompts_btn_clear_all,
                false,
                CanvasAction::Emit(SettingsEvent::PromptDecisionsCleared { prompt_ids }),
            );
        }
        y += 36.0;

        if generic_entries.is_empty() {
            let empty_card = Rect::new(x, y, w, 48.0);
            let (border, border_w) =
                self.card_border_style(Some("prompts_and_behavior.remembered_decisions"));
            canvas.outlined(empty_card, 4.0, Token::CARD_BG, border, border_w);
            canvas.text_elided(
                Rect::new(x + 16.0, y + 12.0, (w - 32.0).max(0.0), 24.0),
                strings.prompts_empty_state,
                typography::font_size::BODY,
                Token::TEXT_SECONDARY,
            );
            y += 56.0;
        } else {
            for rec in &generic_entries {
                let item_id = format!("prompts_and_behavior.decision.{}", rec.prompt_id);
                if let Some(desc) = prompt_reg.get(&rec.prompt_id) {
                    if !desc.actions.is_empty() {
                        let mut options: Vec<(String, bool, CanvasAction)> = desc
                            .actions
                            .iter()
                            .map(|opt| {
                                (
                                    opt.label_for(locale).to_owned(),
                                    opt.action_id == rec.action_id,
                                    CanvasAction::Emit(SettingsEvent::PromptDecisionChanged {
                                        prompt_id: rec.prompt_id.clone(),
                                        action_id: opt.action_id.clone(),
                                        scope: desc.scope,
                                    }),
                                )
                            })
                            .collect();
                        options.push((
                            strings.prompts_action_ask_every_time.to_owned(),
                            false,
                            CanvasAction::Emit(SettingsEvent::PromptDecisionForgotten(
                                rec.prompt_id.clone(),
                            )),
                        ));
                        let option_refs: Vec<(&str, bool, CanvasAction)> = options
                            .iter()
                            .map(|(lbl, active, act)| (lbl.as_str(), *active, act.clone()))
                            .collect();
                        y = self.draw_option_card(
                            canvas,
                            x,
                            y,
                            w,
                            desc.title_for(locale),
                            Some(&item_id),
                            &option_refs,
                        );
                        continue;
                    }
                }

                // 未注册残留旧键：只读文案 + 清除按钮。
                let card_h = 52.0;
                let card = Rect::new(x, y, w, card_h);
                let (border, border_w) = self.card_border_style(Some(&item_id));
                canvas.outlined(card, 4.0, Token::CARD_BG, border, border_w);
                let label = format!(
                    "{} ({}: {})",
                    rec.prompt_id, strings.prompts_badge_unregistered, rec.action_id
                );
                canvas.text_elided(
                    Rect::new(x + 16.0, y + 12.0, (w - 120.0).max(0.0), 28.0),
                    &label,
                    typography::font_size::BODY,
                    Token::TEXT_PRIMARY,
                );
                self.draw_button(
                    canvas,
                    Rect::new(x + w - 92.0, y + 11.0, 76.0, 30.0),
                    strings.prompts_btn_clear_one,
                    false,
                    CanvasAction::Emit(SettingsEvent::PromptDecisionForgotten(
                        rec.prompt_id.clone(),
                    )),
                );
                y += card_h + 8.0;
            }
        }

        // 分节 2：窗口与调试行为。
        y += 8.0;
        canvas.text_elided(
            Rect::new(x, y, w, 26.0),
            strings.prompts_section_behavior_title,
            typography::font_size::BODY_STRONG,
            Token::TEXT_PRIMARY,
        );
        y += 32.0;

        if self.supports_window_close_policy {
            let current_close = self
                .state
                .prompts_and_behavior
                .prompt_decisions
                .window_close_action();
            y = self.draw_option_card(
                canvas,
                x,
                y,
                w,
                strings.prompts_window_close_label,
                Some("prompts_and_behavior.window_close"),
                &[
                    (
                        strings.prompts_window_close_ask,
                        current_close.is_none(),
                        CanvasAction::Emit(SettingsEvent::WindowCloseBehaviorChanged(None)),
                    ),
                    (
                        strings.prompts_window_close_minimize_to_tray,
                        current_close == Some(PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY),
                        CanvasAction::Emit(SettingsEvent::WindowCloseBehaviorChanged(Some(
                            PROMPT_ACTION_WINDOW_CLOSE_MINIMIZE_TO_TRAY.to_owned(),
                        ))),
                    ),
                    (
                        strings.prompts_window_close_exit,
                        current_close == Some(PROMPT_ACTION_WINDOW_CLOSE_EXIT),
                        CanvasAction::Emit(SettingsEvent::WindowCloseBehaviorChanged(Some(
                            PROMPT_ACTION_WINDOW_CLOSE_EXIT.to_owned(),
                        ))),
                    ),
                ],
            );
        }

        let policy = self.state.prompts_and_behavior.devtools_policy;
        let mut devtools_opts = vec![
            (
                strings.prompts_devtools_enabled,
                policy == DevToolsPolicy::Enabled,
                CanvasAction::Emit(SettingsEvent::DevToolsPolicyChanged(
                    DevToolsPolicy::Enabled,
                )),
            ),
            (
                strings.prompts_devtools_hotkey_only,
                policy == DevToolsPolicy::HotkeyOnly,
                CanvasAction::Emit(SettingsEvent::DevToolsPolicyChanged(
                    DevToolsPolicy::HotkeyOnly,
                )),
            ),
            (
                strings.prompts_devtools_disabled,
                policy == DevToolsPolicy::Disabled,
                CanvasAction::Emit(SettingsEvent::DevToolsPolicyChanged(
                    DevToolsPolicy::Disabled,
                )),
            ),
        ];
        if policy != DevToolsPolicy::Disabled {
            devtools_opts.push((
                strings.prompts_devtools_btn_open,
                false,
                CanvasAction::Emit(SettingsEvent::DevToolsOpenRequested),
            ));
        }
        y = self.draw_option_card(
            canvas,
            x,
            y,
            w,
            strings.prompts_devtools_label,
            Some("prompts_and_behavior.devtools"),
            &devtools_opts,
        );
        y
    }

    /// 绘制带标题与右侧开关的设置卡片。
    #[allow(clippy::too_many_arguments)]
    fn draw_switch_card(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        x: f32,
        y: f32,
        w: f32,
        title: &str,
        item_id: Option<&str>,
        on: bool,
        strings: &SettingsStrings,
        action: CanvasAction,
    ) -> f32 {
        let card_h = 52.0;
        let card = Rect::new(x, y, w, card_h);
        let (border, border_w) = self.card_border_style(item_id);
        canvas.outlined(card, 4.0, Token::CARD_BG, border, border_w);
        canvas.text_elided(
            Rect::new(x + 16.0, y + 12.0, (w - 128.0).max(0.0), 28.0),
            title,
            typography::font_size::BODY,
            Token::TEXT_PRIMARY,
        );
        let sw_rect = Rect::new(x + w - 104.0, y + 10.0, 88.0, 32.0);
        let ctrl = self.router.control_state(sw_rect, on, false);
        let sw_desc =
            SwitchDesc::labeled("", on).with_state_labels(strings.toggle_on, strings.toggle_off);
        let node_id = self.alloc_node_id();
        canvas.emit_widget(node_id, &sw_desc, sw_rect, ctrl, &on);
        self.register_hit(sw_rect, action);
        y + card_h + 8.0
    }

    /// 绘制标准按钮并向路由器登记热区。
    fn draw_button(
        &mut self,
        canvas: &mut UiCanvas<'_>,
        rect: Rect,
        label: &str,
        active: bool,
        action: CanvasAction,
    ) {
        let ctrl = self.router.control_state(rect, active, false);
        let btn = ButtonDesc::label(label)
            .variant(if active {
                ButtonVariant::Primary
            } else {
                ButtonVariant::Secondary
            })
            .size(ButtonSize::Sm)
            .selected(active);
        let node_id = self.alloc_node_id();
        canvas.emit_widget(node_id, &btn, rect, ctrl, &());
        self.register_hit(rect, action);
    }
}

/// 圆角设置区块宽屏并排 / 窄屏堆叠的响应式断点宽度（逻辑像素，与声明式设置页保持一致）。
const CORNER_PREVIEW_STACK_BREAKPOINT: f32 = 640.0;

/// 圆角实时预览卡片内边距（逻辑像素）。
const CORNER_PREVIEW_CARD_PAD: f32 = 12.0;

/// 圆角设置双栏并排时的栏间距（逻辑像素）。
const CORNER_PREVIEW_COLUMN_GAP: f32 = 12.0;

/// 窄屏通栏堆叠时圆角预览画布的最大居中宽度（逻辑像素）。
const CORNER_PREVIEW_MAX_CANVAS_WIDTH: f32 = 360.0;

/// 按当前语言包的双语 `SettingsStrings` 格式化圆角实时预览卡片底部的实时参数读数与参考线图例。
fn format_corner_preview_readout(
    settings: CornerSettings,
    shows_css_ref: bool,
    strings: &SettingsStrings,
) -> (String, &'static str) {
    let preset_label = match settings.preset {
        CornerPreset::Sharp => strings.corner_preset_sharp,
        CornerPreset::CssRound => strings.corner_preset_css_round,
        CornerPreset::XiaomiAlive => strings.corner_preset_xiaomi,
        CornerPreset::IosSquircle => strings.corner_preset_ios,
        CornerPreset::Custom => strings.corner_preset_custom,
    };
    let primary = if settings.is_sharp() {
        format!("{preset_label} · {}", strings.corner_preview_sharp_readout)
    } else {
        format!(
            "{preset_label} · n = {:.2} · {:.2}x",
            settings.effective_n(),
            settings.effective_radius_scale(),
        )
    };
    let secondary = if shows_css_ref {
        strings.corner_preview_reference_legend
    } else if settings.is_sharp() {
        strings.corner_preview_pill_exempt_note
    } else {
        strings.corner_preview_reference_exact
    };
    (primary, secondary)
}

/// 将 [`SettingsState`] 中的主题、表面材质、圆角、有效窗口后景材质、后景效果强度与界面缩放
/// 统一同步至门面 [`AppContext`]（非 `FollowDesktop` 或高对比度下自动挂起窗口后景，不篡改持久化值）。
pub fn apply_settings_to_facade_context(
    state: &SettingsState,
    ctx: &mut AppContext,
    system_dark: bool,
) {
    let effective_theme = state.effective_theme_kind(system_dark);
    ctx.set_theme(effective_theme);
    ctx.set_surface_style(state.appearance.surface_style);
    ctx.set_corner_settings(state.appearance.corner);
    let target_backdrop =
        state.effective_window_backdrop(effective_theme, ctx.transparency_enabled());
    ctx.set_backdrop(BackdropPreference::from_window_backdrop(Some(
        target_backdrop,
    )));
    ctx.set_backdrop_strength(state.appearance.effective_backdrop_strength());
    let _ = ctx.set_ui_scale(state.display.clamped_ui_scale());
}

/// 将水平滑块槽内指针横坐标换算为 `0.0..=1.0`（步进 `0.01`）的后景强度值。
fn slider_value_from_x(x: f32, rect: Rect) -> f32 {
    let pad = 8.0_f32.min(rect.size.x * 0.25);
    let span = (rect.size.x - pad * 2.0).max(1.0);
    let ratio = ((x - (rect.origin.x + pad)) / span).clamp(0.0, 1.0);
    sanitize_backdrop_strength((ratio * 100.0).round() / 100.0)
}

/// 按字符宽度估算分段选项按钮宽度（ASCII 约 `8px`，CJK 等宽非 ASCII 字符约 `14px`）。
fn estimate_option_button_width(label: &str) -> f32 {
    let text_w: f32 = label
        .chars()
        .map(|ch| if ch.is_ascii() { 8.0 } else { 14.0 })
        .sum();
    (text_w + 24.0).max(44.0)
}

/// 直接在 `UiCanvas` 上绘制精确 24 位 RGB 色块（复用直接 RGBA8 渐变载荷，按悬停与选中状态输出 1–3 图元）。
fn draw_hex_swatch(canvas: &mut UiCanvas<'_>, rect: Rect, rgb: u32, selected: bool, hovered: bool) {
    let radius = 4.0_f32;
    let rgba = [
        ((rgb >> 16) & 0xFF) as u8,
        ((rgb >> 8) & 0xFF) as u8,
        (rgb & 0xFF) as u8,
        255,
    ];
    let mut primitives = Vec::with_capacity(3);
    let payloads = vec![GpuPayload::gradient_linear_rgba(
        [0.0, 0.5],
        [1.0, 0.5],
        rgba,
        rgba,
        1.0,
    )];

    let mut body = instance(
        rect,
        [radius; 4],
        Token::NONE,
        Token::NONE,
        0.0,
        0.0,
        PrimType::RoundedRect,
        SubElement::Background,
        10,
    );
    body.prim_type_and_flags = GpuPrimitiveInstance::pack_type(
        PrimType::RoundedRect,
        BlendMode::Normal,
        PrimFlags::with_sub(SubElement::Background, PrimFlags::GRADIENT_LINEAR).bits(),
    );
    body.extra_payload_idx = 0;
    body.z_and_opacity = GpuPrimitiveInstance::pack_z_opacity(10, 1.0);
    primitives.push(body);

    if hovered {
        primitives.push(outlined(
            rect,
            radius,
            Token::NONE,
            Token::OUTLINE_STRONG,
            1.0,
            0.0,
            11,
        ));
    }
    if selected {
        primitives.push(outlined(
            rect.inflate(2.0),
            radius + 2.0,
            Token::NONE,
            Token::PRIMARY,
            2.0,
            0.0,
            12,
        ));
    }

    canvas.widget(WidgetOutput {
        primitives,
        payloads,
        ..WidgetOutput::default()
    });
}

#[cfg(test)]
mod tests {
    use std::fs;

    use unbound_icons::IconAtlas;
    use unbound_math::{Rect, Vec2};
    use unbound_theme::ThemePreference;

    use super::{
        BuiltinSettingsModule, JsonSettingsStore, Locale, SettingsCanvasView, SettingsEvent,
        SettingsState,
    };
    use crate::canvas::UiCanvas;
    use crate::text::TextSystem;

    #[test]
    fn json_settings_store_falls_back_on_missing_and_corrupt_and_roundtrips() {
        let dir =
            std::env::temp_dir().join(format!("unbound_ui_settings_test_{}", std::process::id()));
        let path = dir.join("settings.json");
        let _ = fs::remove_dir_all(&dir);

        let store = JsonSettingsStore::new(&path);
        assert_eq!(store.load_or_default(), SettingsState::default());

        let mut custom = SettingsState::default();
        custom.appearance.theme = ThemePreference::Light;
        custom.display.ui_scale = 1.5;
        custom.language.locale_tag = "zh-CN".to_owned();

        assert!(store.save(&custom).is_ok());
        assert_eq!(store.load_or_default(), custom);

        // 损坏 JSON 时必须安全回退默认值而非 panic。
        assert!(fs::write(&path, "{ invalid json").is_ok());
        assert_eq!(store.load_or_default(), SettingsState::default());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn canvas_view_renders_cycles_theme_and_handles_input_without_gpu() {
        let mut view = SettingsCanvasView::with_defaults();
        let mut text = TextSystem::new();
        let mut icon_atlas = IconAtlas::new();
        icon_atlas.begin_frame(1);

        {
            let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, 1.0);
            view.render(
                &mut canvas,
                Rect::new(0.0, 0.0, 1080.0, 720.0),
                Locale::EnUs,
            );
            assert!(!canvas.primitives.is_empty());
        }

        // 三态明暗循环切换。
        assert_eq!(
            view.cycle_theme_three_state(),
            SettingsEvent::ThemeChanged(ThemePreference::Light)
        );
        assert_eq!(
            view.cycle_theme_three_state(),
            SettingsEvent::ThemeChanged(ThemePreference::Dark)
        );
        assert_eq!(
            view.cycle_theme_three_state(),
            SettingsEvent::ThemeChanged(ThemePreference::System)
        );

        // 搜索输入与退格。
        view.handle_text_input('m');
        view.handle_text_input('i');
        assert_eq!(view.view_state.search_query, "mi");
        view.handle_backspace();
        assert_eq!(view.view_state.search_query, "m");

        // 点击空白区不崩溃且不产生伪事件。
        assert!(view.handle_click(Vec2::new(1.0, 1.0)).is_empty());
        view.handle_scroll(120.0);
        view.apply_system_dark(false);
        assert_eq!(
            view.state.effective_theme_kind(view.system_dark),
            unbound_theme::ThemeKind::Light
        );
        view.view_state
            .navigate_to(BuiltinSettingsModule::Motion, None);

        // 切换到第 8 内置模块「提示与行为」并渲染（验证穷举分支与门面重导出）。
        view.supports_window_close_policy = true;
        view.view_state
            .navigate_to(BuiltinSettingsModule::PromptsAndBehavior, None);
        {
            let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, 1.0);
            view.render(
                &mut canvas,
                Rect::new(0.0, 0.0, 1080.0, 720.0),
                Locale::ZhCn,
            );
            assert!(!canvas.primitives.is_empty());
        }
    }

    #[test]
    fn preview_card_desc_passes_real_mode_backdrop_and_blur_without_spoof() {
        use unbound_theme::{BackdropPreferenceKind, BackgroundMode};

        let mut view = SettingsCanvasView::with_defaults();
        view.state.background.mode = BackgroundMode::FollowDesktop;
        view.state.appearance.backdrop = BackdropPreferenceKind::None;
        view.state.background.solid_color = 0x11_2233;

        let desc = view.build_preview_card_desc();
        assert_eq!(desc.background_mode, BackgroundMode::FollowDesktop);
        assert_eq!(desc.backdrop_kind, BackdropPreferenceKind::None);
        assert_eq!(desc.blur_strength, 0.0);

        view.state.background.mode = BackgroundMode::Slideshow;
        view.state.background.blur_strength = 0.75;
        let media_desc = view.build_preview_card_desc();
        assert_eq!(media_desc.background_mode, BackgroundMode::Slideshow);
        assert!((media_desc.blur_strength - 0.75).abs() < 1e-6);
    }

    #[test]
    fn background_module_renders_backdrop_under_follow_desktop_and_blur_under_custom_media() {
        use unbound_theme::BackgroundMode;

        let mut view = SettingsCanvasView::with_defaults();
        view.view_state
            .navigate_to(BuiltinSettingsModule::Background, None);
        let mut text = TextSystem::new();
        let mut icon_atlas = IconAtlas::new();
        icon_atlas.begin_frame(1);

        // 1. FollowDesktop：渲染 draw_backdrop_card，产出图元。
        view.state.background.mode = BackgroundMode::FollowDesktop;
        {
            let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, 1.0);
            view.render(
                &mut canvas,
                Rect::new(0.0, 0.0, 1080.0, 960.0),
                Locale::EnUs,
            );
            assert!(!canvas.primitives.is_empty());
            let has_backdrop_hit = view.router.targets().iter().any(|(_, action)| {
                matches!(
                    action,
                    super::CanvasAction::Emit(SettingsEvent::BackdropChanged(_))
                )
            });
            assert!(
                has_backdrop_hit,
                "FollowDesktop must render draw_backdrop_card with BackdropChanged hits"
            );
        }

        // 2. Picture / Slideshow / Video：渲染 draw_blur_card，不包含 BackdropChanged 热区。
        for mode in [
            BackgroundMode::Picture,
            BackgroundMode::Slideshow,
            BackgroundMode::Video,
        ] {
            view.state.background.mode = mode;
            view.state.background.blur_strength = 0.0;
            let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, 1.0);
            view.render(
                &mut canvas,
                Rect::new(0.0, 0.0, 1080.0, 1400.0),
                Locale::EnUs,
            );
            assert!(!canvas.primitives.is_empty());
            let has_backdrop_hit = view.router.targets().iter().any(|(_, action)| {
                matches!(
                    action,
                    super::CanvasAction::Emit(SettingsEvent::BackdropChanged(_))
                )
            });
            assert!(
                !has_backdrop_hit,
                "custom media mode {mode:?} must not render BackdropChanged hits"
            );
            let has_blur_hit = view.router.targets().iter().any(|(_, action)| {
                matches!(
                    action,
                    super::CanvasAction::Emit(SettingsEvent::BackgroundChanged(bg))
                        if (bg.blur_strength - 0.5).abs() < 1e-6
                )
            });
            assert!(
                has_blur_hit,
                "custom media mode {mode:?} must render draw_blur_card with blur preset hits"
            );
        }
    }

    #[test]
    fn appearance_corner_preview_updates_with_presets_scales_and_exempts_pill() {
        use unbound_gpu::data::PrimType;
        use unbound_math::corner::{CORNER_N_BEVEL, CORNER_N_IOS_SQUIRCLE, CORNER_N_ROUND};
        use unbound_math::f16;
        use unbound_theme::{
            CornerContext, CornerPreset, CornerRadiusScale, CornerSettings, Token,
        };

        let mut text = TextSystem::new();
        let mut icon_atlas = IconAtlas::new();
        icon_atlas.begin_frame(1);

        let cases = [
            (
                CornerSettings {
                    preset: CornerPreset::CssRound,
                    radius_scale: CornerRadiusScale::Standard,
                    custom_n: CORNER_N_ROUND,
                },
                false,
                false,
            ),
            (
                CornerSettings {
                    preset: CornerPreset::XiaomiAlive,
                    radius_scale: CornerRadiusScale::Standard,
                    custom_n: 3.0,
                },
                true,
                false,
            ),
            (
                CornerSettings {
                    preset: CornerPreset::IosSquircle,
                    radius_scale: CornerRadiusScale::Generous,
                    custom_n: CORNER_N_IOS_SQUIRCLE,
                },
                true,
                false,
            ),
            (
                CornerSettings {
                    preset: CornerPreset::Custom,
                    radius_scale: CornerRadiusScale::Standard,
                    custom_n: CORNER_N_BEVEL,
                },
                true,
                false,
            ),
            (
                CornerSettings {
                    preset: CornerPreset::Sharp,
                    radius_scale: CornerRadiusScale::Generous,
                    custom_n: CORNER_N_IOS_SQUIRCLE,
                },
                false,
                true,
            ),
            (
                CornerSettings {
                    preset: CornerPreset::IosSquircle,
                    radius_scale: CornerRadiusScale::None,
                    custom_n: CORNER_N_IOS_SQUIRCLE,
                },
                false,
                true,
            ),
        ];

        for (corner, expect_css_ref, expect_sharp) in cases {
            let mut view = SettingsCanvasView::with_defaults();
            view.state.appearance.corner = corner;

            // 故意注入不同的画布全局 CornerContext，验证预览图元全部 CORNER_EXEMPT 不被二次覆写。
            let foreign_ctx = CornerContext::new(CornerSettings {
                preset: CornerPreset::Sharp,
                radius_scale: CornerRadiusScale::None,
                custom_n: CORNER_N_BEVEL,
            });
            let mut canvas =
                UiCanvas::new(&mut text, &mut icon_atlas, 1.0).with_corner_context(foreign_ctx);
            view.render(
                &mut canvas,
                Rect::new(0.0, 0.0, 1080.0, 1500.0),
                Locale::EnUs,
            );

            let frame = canvas
                .primitives
                .iter()
                .find(|p| {
                    p.fill_token_or_uv == u32::from(Token::SURFACE_SUNKEN.raw())
                        && p.is_corner_exempt()
                        && p.size[0] >= 180.0
                })
                .expect("corner preview frame must be emitted in appearance view");
            let frame_x0 = frame.local_pos[0];
            let frame_y0 = frame.local_pos[1];
            let frame_x1 = frame_x0 + frame.size[0];
            let frame_y1 = frame_y0 + frame.size[1];

            let preview_prims: Vec<_> = canvas
                .primitives
                .iter()
                .filter(|p| {
                    p.is_corner_exempt()
                        && p.local_pos[0] >= frame_x0 - 0.5
                        && p.local_pos[1] >= frame_y0 - 0.5
                        && p.local_pos[0] + p.size[0] <= frame_x1 + 0.5
                        && p.local_pos[1] + p.size[1] <= frame_y1 + 0.5
                })
                .collect();
            assert!(
                preview_prims.len() >= 6,
                "corner={corner:?} must emit composite preview primitives"
            );

            let hero = preview_prims
                .iter()
                .find(|p| p.fill_token_or_uv == u32::from(Token::PRIMARY_SOFT.raw()))
                .expect("hero specimen must be emitted inside preview frame");
            let hero_radii = f16::unpack_radii(hero.corner_radii);
            if expect_sharp {
                assert_eq!(hero_radii, [0.0; 4]);
            } else {
                assert!(
                    hero_radii[0] > 8.0,
                    "non-sharp hero radius must be prominent"
                );
                assert!(
                    (hero.corner_n() - corner.effective_n()).abs() < 1e-4,
                    "hero specimen must encode effective_n={}",
                    corner.effective_n()
                );
            }

            let css_strokes: Vec<_> = preview_prims
                .iter()
                .filter(|p| {
                    p.prim_type() == PrimType::Stroke
                        && p.border_token_or_tex == u32::from(Token::ON_SURFACE_MUTED.raw())
                })
                .collect();
            if expect_css_ref {
                assert_eq!(css_strokes.len(), 1);
                assert!((css_strokes[0].corner_n() - CORNER_N_ROUND).abs() < 1e-4);
            } else {
                assert!(css_strokes.is_empty());
            }

            // 微缩 Pill 开关滑块在任意模式（含 Sharp / None）下均保持正圆豁免。
            let pill_knob = preview_prims
                .iter()
                .find(|p| p.fill_token_or_uv == u32::from(Token::CONTROL_THUMB_ON.raw()))
                .expect("pill switch thumb must be emitted inside preview frame");
            assert!(f16::unpack_radii(pill_knob.corner_radii)[0] > 1.5);
            assert!((pill_knob.corner_n() - CORNER_N_ROUND).abs() < 1e-4);

            // 预览区域为纯只读展示：点击预览中心不得产生设置事件。
            let center = Vec2::new((frame_x0 + frame_x1) * 0.5, (frame_y0 + frame_y1) * 0.5);
            assert!(view.handle_click(center).is_empty());
        }
    }

    #[test]
    fn appearance_corner_section_switches_side_by_side_and_stacked_without_overflow() {
        use unbound_theme::Token;

        let mut text = TextSystem::new();
        let mut icon_atlas = IconAtlas::new();
        icon_atlas.begin_frame(1);

        // 1. 宽屏（内容列宽度 >= 640px）：左侧控制选项与右侧预览卡片并排排布且零溢出。
        let mut wide_view = SettingsCanvasView::with_defaults();
        let wide_viewport = Rect::new(0.0, 0.0, 1080.0, 1500.0);
        {
            let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, 1.0);
            wide_view.render(&mut canvas, wide_viewport, Locale::EnUs);

            let corner_hits: Vec<Rect> = wide_view
                .router
                .targets()
                .iter()
                .filter_map(|(r, action)| match action {
                    super::CanvasAction::Emit(
                        SettingsEvent::CornerPresetChanged(_)
                        | SettingsEvent::CornerRadiusScaleChanged(_),
                    ) => Some(*r),
                    _ => None,
                })
                .collect();
            assert!(!corner_hits.is_empty());
            let max_ctrl_right = corner_hits
                .iter()
                .map(|r| r.max().x)
                .fold(f32::NEG_INFINITY, f32::max);
            let min_ctrl_top = corner_hits
                .iter()
                .map(|r| r.origin.y)
                .fold(f32::INFINITY, f32::min);
            let max_ctrl_bottom = corner_hits
                .iter()
                .map(|r| r.max().y)
                .fold(f32::NEG_INFINITY, f32::max);

            let frame = canvas
                .primitives
                .iter()
                .find(|p| {
                    p.fill_token_or_uv == u32::from(Token::SURFACE_SUNKEN.raw())
                        && p.is_corner_exempt()
                        && p.size[0] >= 180.0
                })
                .expect("wide layout must emit corner preview frame");
            assert!(
                frame.local_pos[0] > max_ctrl_right,
                "wide layout must place corner preview to the right of controls"
            );
            assert!(
                frame.local_pos[1] < max_ctrl_bottom
                    && frame.local_pos[1] + frame.size[1] > min_ctrl_top,
                "wide layout corner preview must align side-by-side with corner controls"
            );
            assert!(frame.local_pos[0] + frame.size[0] <= wide_viewport.max().x);
        }

        // 2. 窄屏（内容列宽度 < 640px）：预览卡片自动堆叠到圆角控制卡片下方且不越出视口。
        let mut narrow_view = SettingsCanvasView::with_defaults();
        let narrow_viewport = Rect::new(0.0, 0.0, 520.0, 1800.0);
        {
            let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, 1.0);
            narrow_view.render(&mut canvas, narrow_viewport, Locale::EnUs);

            let max_ctrl_bottom = narrow_view
                .router
                .targets()
                .iter()
                .filter_map(|(r, action)| match action {
                    super::CanvasAction::Emit(
                        SettingsEvent::CornerPresetChanged(_)
                        | SettingsEvent::CornerRadiusScaleChanged(_),
                    ) => Some(r.max().y),
                    _ => None,
                })
                .fold(f32::NEG_INFINITY, f32::max);

            let frame = canvas
                .primitives
                .iter()
                .find(|p| {
                    p.fill_token_or_uv == u32::from(Token::SURFACE_SUNKEN.raw())
                        && p.is_corner_exempt()
                        && p.size[0] >= 120.0
                })
                .expect("narrow layout must emit corner preview frame");
            assert!(
                frame.local_pos[1] >= max_ctrl_bottom,
                "narrow layout must stack corner preview below corner controls"
            );
            assert!(frame.local_pos[0] >= narrow_viewport.origin.x);
            assert!(frame.local_pos[0] + frame.size[0] <= narrow_viewport.max().x);
        }
    }

    #[test]
    fn appearance_corner_preview_renders_across_dark_light_and_high_contrast_themes() {
        use unbound_theme::{CornerPreset, CornerRadiusScale, CornerSettings, Token};

        let mut text = TextSystem::new();
        let mut icon_atlas = IconAtlas::new();
        icon_atlas.begin_frame(1);

        for (theme, high_contrast) in [
            (ThemePreference::Dark, false),
            (ThemePreference::Light, false),
            (ThemePreference::HighContrast, true),
        ] {
            let mut view = SettingsCanvasView::with_defaults();
            view.state.appearance.theme = theme;
            view.state.appearance.corner = CornerSettings {
                preset: CornerPreset::XiaomiAlive,
                radius_scale: CornerRadiusScale::Generous,
                custom_n: 3.0,
            };

            let mut canvas =
                UiCanvas::new(&mut text, &mut icon_atlas, 1.0).with_high_contrast(high_contrast);
            view.render(
                &mut canvas,
                Rect::new(0.0, 0.0, 1080.0, 1500.0),
                Locale::ZhCn,
            );

            assert!(
                canvas.primitives.iter().any(|p| {
                    p.fill_token_or_uv == u32::from(Token::SURFACE_SUNKEN.raw())
                        && p.is_corner_exempt()
                }),
                "theme={theme:?} must emit token-based corner preview frame"
            );
        }

        let en = super::SettingsStrings::for_locale(Locale::EnUs);
        let zh = super::SettingsStrings::for_locale(Locale::ZhCn);

        for strings in [en, zh] {
            let (sharp_primary, sharp_secondary) = super::format_corner_preview_readout(
                CornerSettings {
                    preset: CornerPreset::Sharp,
                    radius_scale: CornerRadiusScale::Standard,
                    custom_n: 2.0,
                },
                false,
                &strings,
            );
            assert!(sharp_primary.contains(strings.corner_preset_sharp));
            assert!(sharp_primary.contains(strings.corner_preview_sharp_readout));
            assert_eq!(sharp_secondary, strings.corner_preview_pill_exempt_note);

            let (xiaomi_primary, xiaomi_secondary) = super::format_corner_preview_readout(
                CornerSettings {
                    preset: CornerPreset::XiaomiAlive,
                    radius_scale: CornerRadiusScale::Generous,
                    custom_n: 3.0,
                },
                true,
                &strings,
            );
            assert!(xiaomi_primary.contains(strings.corner_preset_xiaomi));
            assert!(xiaomi_primary.contains("3.00"));
            assert!(xiaomi_primary.contains("1.50x"));
            assert_eq!(xiaomi_secondary, strings.corner_preview_reference_legend);

            let (_, css_secondary) = super::format_corner_preview_readout(
                CornerSettings {
                    preset: CornerPreset::CssRound,
                    radius_scale: CornerRadiusScale::Standard,
                    custom_n: 2.0,
                },
                false,
                &strings,
            );
            assert_eq!(css_secondary, strings.corner_preview_reference_exact);
        }
    }

    #[test]
    fn backdrop_strength_slider_visibility_click_dispatch_and_facade_sync() {
        use crate::app::{AppConfig, AppContext, BackdropPreference, FacadeAppAdapter, UnboundApp};
        use unbound_platform::WindowBackdropMaterial;
        use unbound_theme::{BackdropPreferenceKind, BackgroundMode, ThemePreference};

        let mut view = SettingsCanvasView::with_defaults();
        view.view_state
            .navigate_to(BuiltinSettingsModule::Background, None);
        let mut text = TextSystem::new();
        let mut icon_atlas = IconAtlas::new();
        icon_atlas.begin_frame(1);

        // 1. FollowDesktop + Mica + Dark：渲染后景强度滑块并可点击触发 BackdropStrengthChanged。
        view.state.background.mode = BackgroundMode::FollowDesktop;
        view.state.appearance.backdrop = BackdropPreferenceKind::Mica;
        view.state.appearance.theme = ThemePreference::Dark;
        let track_rect = {
            let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, 1.0);
            view.render(
                &mut canvas,
                Rect::new(0.0, 0.0, 1080.0, 960.0),
                Locale::EnUs,
            );
            view.router
                .targets()
                .iter()
                .find_map(|(_, action)| match action {
                    super::CanvasAction::SetBackdropStrengthTrack(r) => Some(*r),
                    _ => None,
                })
                .expect("FollowDesktop + Mica must render backdrop_strength slider")
        };

        let mid = track_rect.center();
        let events = view.handle_click(mid);
        assert_eq!(events.len(), 1);
        match events[0] {
            SettingsEvent::BackdropStrengthChanged(v) => {
                assert!(
                    (v - 0.5).abs() <= 0.02,
                    "expected ~0.5 at midpoint, got {v}"
                );
                assert!((view.state.appearance.backdrop_strength - v).abs() < 1e-6);
                assert!((view.view_state.backdrop_strength_input - v).abs() < 1e-6);
            }
            ref other => panic!("expected BackdropStrengthChanged, got {other:?}"),
        }

        // 2. Backdrop = None、HighContrast 或自定义图片模式下隐藏滑块，且不篡改持久化值。
        let saved_strength = view.state.appearance.backdrop_strength;
        view.state.appearance.backdrop = BackdropPreferenceKind::None;
        {
            let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, 1.0);
            view.render(
                &mut canvas,
                Rect::new(0.0, 0.0, 1080.0, 960.0),
                Locale::EnUs,
            );
            assert!(
                !view
                    .router
                    .targets()
                    .iter()
                    .any(|(_, a)| matches!(a, super::CanvasAction::SetBackdropStrengthTrack(_))),
                "BackdropPreferenceKind::None must hide backdrop_strength slider"
            );
        }
        assert!((view.state.appearance.backdrop_strength - saved_strength).abs() < 1e-6);

        view.state.appearance.backdrop = BackdropPreferenceKind::Acrylic;
        view.state.appearance.theme = ThemePreference::HighContrast;
        {
            let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, 1.0);
            view.render(
                &mut canvas,
                Rect::new(0.0, 0.0, 1080.0, 960.0),
                Locale::EnUs,
            );
            assert!(
                !view
                    .router
                    .targets()
                    .iter()
                    .any(|(_, a)| matches!(a, super::CanvasAction::SetBackdropStrengthTrack(_))),
                "HighContrast theme must hide backdrop_strength slider"
            );
        }

        // 3. sync_to_app_context 经 FacadeAppAdapter 将后景材质与强度同步至底层 AppRuntime。
        view.state.appearance.theme = ThemePreference::Dark;
        view.state.appearance.backdrop = BackdropPreferenceKind::Acrylic;
        view.state.appearance.backdrop_strength = 0.42;

        struct SettingsSyncApp {
            view: SettingsCanvasView,
            synced: bool,
        }
        impl UnboundApp for SettingsSyncApp {
            fn title(&self) -> &str {
                "SettingsSync"
            }
            fn on_pointer_move(&mut self, ctx: &mut AppContext, _x: f32, _y: f32) {
                if !self.synced {
                    self.synced = true;
                    self.view.sync_to_app_context(ctx);
                }
            }
            fn draw(&mut self, _ctx: &AppContext, _canvas: &mut UiCanvas<'_>) {}
        }

        let adapter = FacadeAppAdapter::new(
            AppConfig::default(),
            SettingsSyncApp {
                view,
                synced: false,
            },
        );
        let mut rt = unbound_app::AppRuntime::new(adapter, Vec2::new(800.0, 600.0));
        let _ = rt.dispatch(unbound_app::AppEvent::PointerMove {
            pos: Vec2::new(10.0, 10.0),
            hovered: None,
        });
        assert_eq!(rt.backdrop(), Some(WindowBackdropMaterial::Acrylic));
        assert!((rt.backdrop_strength() - 0.42).abs() < 1e-6);
        assert_eq!(
            rt.app().ui_context().backdrop(),
            BackdropPreference::Acrylic
        );
        assert!((rt.app().ui_context().backdrop_strength() - 0.42).abs() < 1e-6);
    }

    #[test]
    fn backdrop_strength_slider_continuous_drag_emits_live_preview_events() {
        use unbound_theme::{BackdropPreferenceKind, BackgroundMode, ThemePreference};

        let mut view = SettingsCanvasView::with_defaults();
        view.view_state
            .navigate_to(BuiltinSettingsModule::Background, None);
        view.state.background.mode = BackgroundMode::FollowDesktop;
        view.state.appearance.backdrop = BackdropPreferenceKind::Mica;
        view.state.appearance.theme = ThemePreference::Dark;

        let mut text = TextSystem::new();
        let mut icon_atlas = IconAtlas::new();
        icon_atlas.begin_frame(1);

        let track_rect = {
            let mut canvas = UiCanvas::new(&mut text, &mut icon_atlas, 1.0);
            view.render(
                &mut canvas,
                Rect::new(0.0, 0.0, 1080.0, 960.0),
                Locale::EnUs,
            );
            view.router
                .targets()
                .iter()
                .find_map(|(_, action)| match action {
                    super::CanvasAction::SetBackdropStrengthTrack(r) => Some(*r),
                    _ => None,
                })
                .expect("backdrop_strength slider track must be rendered")
        };

        // 1. 按下滑块轨道起点（约 25% 位置）立即捕获并产出首次事件。
        let start_x = track_rect.origin.x + track_rect.size.x * 0.25;
        let down_events = view.handle_pointer_down(Vec2::new(start_x, track_rect.center().y));
        assert!(view.is_dragging_slider());
        assert_eq!(down_events.len(), 1);
        let first_val = view.state.appearance.effective_backdrop_strength();
        assert!((first_val - 0.25).abs() <= 0.02);

        // 2. 连续拖动至 75%（即使纵坐标移出轨道外，捕获态仍持续追踪并逐帧发事件）。
        let drag_x = track_rect.origin.x + track_rect.size.x * 0.75;
        let (needs_redraw, move_events) =
            view.handle_pointer_move(Vec2::new(drag_x, track_rect.origin.y + 120.0));
        assert!(needs_redraw);
        assert_eq!(move_events.len(), 1);
        assert!(
            matches!(move_events[0], SettingsEvent::BackdropStrengthChanged(v) if (v - 0.75).abs() <= 0.02)
        );

        // 3. 同一横坐标下仅纵坐标微移应去重不重复发射事件。
        let (_, dup_events) =
            view.handle_pointer_move(Vec2::new(drag_x, track_rect.origin.y + 140.0));
        assert!(dup_events.is_empty());

        // 4. 拖出轨道左边界应安全钳制到 0.0。
        let (clamp_redraw, clamp_events) =
            view.handle_pointer_move(Vec2::new(track_rect.origin.x - 40.0, track_rect.center().y));
        assert!(clamp_redraw);
        assert_eq!(clamp_events.len(), 1);
        assert!((view.state.appearance.effective_backdrop_strength() - 0.0).abs() < 1e-6);

        // 5. 抬起释放捕获，后续移动不再发射滑块事件。
        assert!(view.handle_pointer_up());
        assert!(!view.is_dragging_slider());
        let (_, post_up_events) = view.handle_pointer_move(track_rect.center());
        assert!(post_up_events.is_empty());
    }
}
