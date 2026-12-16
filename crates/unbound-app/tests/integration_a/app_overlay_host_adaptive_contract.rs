//! 应用层弹层宿主三档视口自适应几何契约集成测试（#1578 / ADR-0106）。
//!
//! 覆盖 5 类应用层宿主弹层在三档视口下的外部可观测几何与滚动行为：
//! 1. `WorkspaceWindowShell` 标签溢出下拉清单（去 `.clamp(44, 320)` + 按需滚动）；
//! 2. `ViewBuilder::overflow_menu_popup`（`Settings` 溢出菜单走 `place_adaptive_popup` + 按需滚动）；
//! 3. `ContextMenu` 注入 DevTools「Inspect Element」项后经 `place_adaptive_popup` 重算防越界；
//! 4. `ViewBuilder::command_palette`（去 `360dp` 硬上限，随视口安全区自适应伸缩）；
//! 5. `AppRuntime::track_search_box_overlay`（对齐 `place_adaptive_popup`，无 `320dp` 截断）。

use unbound_app::settings::{overflow_menu_item_key, overflow_menu_popup_key};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
    WorkspaceContentRenderContext, WorkspaceDelegate, WorkspaceShellConfig, WorkspaceTabMeta,
    WorkspaceWindowShell,
};
use unbound_devtools::DevToolsPolicy;
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    Command, CommandPaletteDesc, CommandPaletteState, ContextMenuState, InputDropdownFooter,
    InputDropdownShortcutItem, MenuDesc, MenuItem, Placement, ScrollbarAxis, SearchBoxDesc,
    SearchBoxMode, SearchBoxState, SearchItem, TOOLTIP_VIEWPORT_MARGIN, place_adaptive_popup,
    workspace_tab_overflow_node,
};
use unbound_workspace::{ContentId, WindowId, Workspace, WorkspacePolicy};

const TALL_VP: Vec2 = Vec2::new(1920.0, 1080.0);
const SHORT_VP: Vec2 = Vec2::new(1280.0, 360.0);
const SAFE_MARGIN: f32 = TOOLTIP_VIEWPORT_MARGIN;

// ============================================================================
// 1. WorkspaceWindowShell 标签溢出下拉三档视口契约
// ============================================================================

struct OverflowShellDelegate;

impl WorkspaceDelegate for OverflowShellDelegate {
    fn tab_meta(&self, content: ContentId) -> WorkspaceTabMeta {
        WorkspaceTabMeta::new(format!("Tab {}", content.raw()))
    }

    fn render_content(
        &mut self,
        _content: ContentId,
        _ctx: &WorkspaceContentRenderContext,
        _ui: &mut ViewBuilder<'_>,
    ) {
    }
}

struct WorkspaceOverflowTestApp {
    shell: WorkspaceWindowShell,
    delegate: OverflowShellDelegate,
}

impl WorkspaceOverflowTestApp {
    fn with_tab_count(count: usize) -> (Self, unbound_workspace::NodeId) {
        let mut ws = Workspace::new(
            WindowId::new(1),
            true,
            ContentId::new(1),
            WorkspacePolicy::default(),
        );
        let gid = ws.root().id();
        for idx in 2..=count {
            let _ = ws.add_tab(gid, ContentId::new(idx as u64), false);
        }
        let mut config = WorkspaceShellConfig::default();
        if count <= 6 {
            // 让极少标签在 1920px 宽窗下同样触发真实溢出按钮挂载，满足锚点存活契约。
            config.tab_sizing = unbound_theme::TabSizingSettings {
                mode: unbound_theme::TabWidthModePreference::Adaptive,
                fixed_width: 280.0,
                min_width: 400.0,
                max_width: 400.0,
            };
        }
        let shell = WorkspaceWindowShell::new(ws, config);
        (
            Self {
                shell,
                delegate: OverflowShellDelegate,
            },
            gid,
        )
    }
}

impl Application for WorkspaceOverflowTestApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        self.shell
            .handle_event(&event, ctx, &mut self.delegate)
            .into_event_outcome()
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        self.shell.render(view, &mut self.delegate);
    }
}

fn open_workspace_overflow_and_frame(
    tab_count: usize,
    viewport: Vec2,
) -> (AppRuntime<WorkspaceOverflowTestApp>, u64) {
    let (app, gid) = WorkspaceOverflowTestApp::with_tab_count(tab_count);
    let group_key = app.shell.group_node_key(gid);
    let popup_key = app.shell.overflow_popup_node_key(gid);
    let trigger_key = workspace_tab_overflow_node(group_key);

    let mut rt = AppRuntime::new(app, viewport);
    rt.invalidate();
    let _ = rt.frame(0.016);
    rt.dispatch(AppEvent::Click {
        node: trigger_key,
        pos: Vec2::new(100.0, 20.0),
        count: 1,
    });
    assert_eq!(
        rt.app().shell.open_overflow_menu_group(),
        Some(gid),
        "click on overflow trigger must open overflow menu group"
    );
    rt.invalidate();
    let _ = rt.frame(0.016);
    (rt, popup_key)
}

#[test]
fn workspace_shell_overflow_dropdown_three_tier_viewport_contract() {
    // 1. 短内容 + 高窗（1920x1080）：紧贴内容自然高度，不激活滚动条。
    let (short_rt, short_popup_key) = open_workspace_overflow_and_frame(4, TALL_VP);
    let short_bounds = short_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == short_popup_key)
        .expect("short workspace overflow dropdown entry")
        .bounds;
    assert!(
        short_bounds.height() < 180.0,
        "short overflow dropdown must hug content tightly, got height={}",
        short_bounds.height()
    );
    let short_scroll = short_rt
        .scroll_areas()
        .iter()
        .find(|a| a.viewport.intersects(&short_bounds))
        .expect("short overflow dropdown scroll area");
    assert!(
        short_rt
            .scrollbar_thumb_rect(short_scroll.id, ScrollbarAxis::Vertical)
            .is_none(),
        "short overflow dropdown must not activate vertical scrollbar"
    );

    // 2. 长内容 + 高窗（1920x1080）：彻底突破旧 320dp 与 600dp 限制，触及安全区后激活滚动条。
    let (long_tall_rt, long_tall_key) = open_workspace_overflow_and_frame(40, TALL_VP);
    let long_tall_bounds = long_tall_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == long_tall_key)
        .expect("long tall workspace overflow dropdown entry")
        .bounds;
    assert!(
        long_tall_bounds.height() > 600.0,
        "long overflow dropdown in 1920x1080 must expand past 600dp, got height={}",
        long_tall_bounds.height()
    );
    assert!(
        long_tall_bounds.origin.y >= SAFE_MARGIN - 0.5
            && long_tall_bounds.max().y <= TALL_VP.y - SAFE_MARGIN + 0.5,
        "long overflow dropdown must stay inside vertical safe viewport: {long_tall_bounds:?}"
    );
    let long_tall_scroll = long_tall_rt
        .scroll_areas()
        .iter()
        .find(|a| a.viewport.intersects(&long_tall_bounds))
        .expect("long tall overflow dropdown scroll area");
    assert!(
        long_tall_rt
            .scrollbar_thumb_rect(long_tall_scroll.id, ScrollbarAxis::Vertical)
            .is_some(),
        "long overflow dropdown exceeding tall viewport must activate vertical scrollbar"
    );

    // 3. 长内容 + 矮窗（1280x360）：严格钳制在安全区内零溢出并激活按需滚动条。
    let (short_vp_rt, short_vp_key) = open_workspace_overflow_and_frame(40, SHORT_VP);
    let short_vp_bounds = short_vp_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == short_vp_key)
        .expect("short viewport workspace overflow dropdown entry")
        .bounds;
    assert!(
        short_vp_bounds.origin.y >= SAFE_MARGIN - 0.5
            && short_vp_bounds.max().y <= SHORT_VP.y - SAFE_MARGIN + 0.5,
        "short viewport overflow dropdown must stay inside safe margins: {short_vp_bounds:?}"
    );
    let short_vp_scroll = short_vp_rt
        .scroll_areas()
        .iter()
        .find(|a| a.viewport.intersects(&short_vp_bounds))
        .expect("short viewport overflow dropdown scroll area");
    assert!(
        short_vp_rt
            .scrollbar_thumb_rect(short_vp_scroll.id, ScrollbarAxis::Vertical)
            .is_some(),
        "long overflow dropdown in 1280x360 must activate vertical scrollbar"
    );
}

// ============================================================================
// 2. Settings 溢出菜单三档视口契约
// ============================================================================

const SETTINGS_OVERFLOW_TRIGGER: u64 = 0x5780_0101;

struct SettingsOverflowTierApp {
    item_count: usize,
    anchor: Rect,
}

impl Application for SettingsOverflowTierApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        let items: Vec<MenuItem> = (0..self.item_count)
            .map(|i| MenuItem::action(format!("Settings Action {i}")))
            .collect();
        let node = view.overflow_menu_popup(
            SETTINGS_OVERFLOW_TRIGGER,
            self.anchor,
            view.ctx.viewport,
            &items,
        );
        assert!(node.is_some());
    }
}

#[test]
fn settings_overflow_menu_three_tier_viewport_contract() {
    let popup_key = overflow_menu_popup_key(SETTINGS_OVERFLOW_TRIGGER);
    let anchor = Rect::new(400.0, 24.0, 32.0, 28.0);

    // 1. 短内容 + 高窗（1920x1080）：紧贴内容高度，不激活滚动条。
    let mut short_rt = AppRuntime::new(
        SettingsOverflowTierApp {
            item_count: 3,
            anchor,
        },
        TALL_VP,
    );
    short_rt.invalidate();
    let _ = short_rt.frame(0.016);
    let short_rect = short_rt
        .widget_rect(popup_key)
        .expect("short settings overflow menu rect");
    assert!(
        short_rect.height() < 160.0,
        "short settings overflow menu must hug content tightly, got height={}",
        short_rect.height()
    );
    let short_scroll = short_rt
        .scroll_areas()
        .iter()
        .find(|a| a.viewport.intersects(&short_rect))
        .expect("short settings overflow scroll area");
    assert!(
        short_rt
            .scrollbar_thumb_rect(short_scroll.id, ScrollbarAxis::Vertical)
            .is_none(),
        "short settings overflow menu must not activate scrollbar"
    );
    assert!(
        short_rt
            .widget_rect(overflow_menu_item_key(SETTINGS_OVERFLOW_TRIGGER, 0))
            .is_some(),
        "menu items must retain deterministic keys"
    );

    // 2. 长内容 + 高窗（1920x1080）：突破 600dp 随视口安全区伸展并激活按需滚动条。
    let mut long_tall_rt = AppRuntime::new(
        SettingsOverflowTierApp {
            item_count: 40,
            anchor,
        },
        TALL_VP,
    );
    long_tall_rt.invalidate();
    let _ = long_tall_rt.frame(0.016);
    let long_tall_rect = long_tall_rt
        .widget_rect(popup_key)
        .expect("long tall settings overflow menu rect");
    assert!(
        long_tall_rect.height() > 600.0,
        "long settings overflow menu in 1920x1080 must expand past 600dp, got height={}",
        long_tall_rect.height()
    );
    assert!(
        long_tall_rect.origin.y >= SAFE_MARGIN - 0.5
            && long_tall_rect.max().y <= TALL_VP.y - SAFE_MARGIN + 0.5,
        "long settings overflow menu must stay within vertical safe viewport: {long_tall_rect:?}"
    );
    let long_tall_scroll = long_tall_rt
        .scroll_areas()
        .iter()
        .find(|a| a.viewport.intersects(&long_tall_rect))
        .expect("long tall settings overflow scroll area");
    assert!(
        long_tall_rt
            .scrollbar_thumb_rect(long_tall_scroll.id, ScrollbarAxis::Vertical)
            .is_some(),
        "long settings overflow menu exceeding tall viewport must activate scrollbar"
    );

    // 3. 长内容 + 矮窗（1280x360）：严格钳制在安全区内零溢出并激活滚动条。
    let mut short_vp_rt = AppRuntime::new(
        SettingsOverflowTierApp {
            item_count: 40,
            anchor,
        },
        SHORT_VP,
    );
    short_vp_rt.invalidate();
    let _ = short_vp_rt.frame(0.016);
    let short_vp_rect = short_vp_rt
        .widget_rect(popup_key)
        .expect("short viewport settings overflow menu rect");
    assert!(
        short_vp_rect.origin.y >= SAFE_MARGIN - 0.5
            && short_vp_rect.max().y <= SHORT_VP.y - SAFE_MARGIN + 0.5,
        "short viewport settings overflow menu must stay inside safe margins: {short_vp_rect:?}"
    );
    let short_vp_scroll = short_vp_rt
        .scroll_areas()
        .iter()
        .find(|a| a.viewport.intersects(&short_vp_rect))
        .expect("short viewport settings overflow scroll area");
    assert!(
        short_vp_rt
            .scrollbar_thumb_rect(short_vp_scroll.id, ScrollbarAxis::Vertical)
            .is_some(),
        "long settings overflow menu in 1280x360 must activate scrollbar"
    );
}

// ============================================================================
// 3. ContextMenu 注入 DevTools 项后重走 place_adaptive_popup 三档视口契约
// ============================================================================

const CTX_MENU_KEY: u64 = 0x5780_0201;

struct ContextMenuDevToolsApp {
    item_count: usize,
    state: ContextMenuState,
}

impl Application for ContextMenuDevToolsApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        let items: Vec<MenuItem> = (0..self.item_count)
            .map(|i| MenuItem::action(format!("Context Action {i}")))
            .collect();
        let desc = MenuDesc::context_menu(Rect::new(0.0, 0.0, 220.0, 0.0), items);
        view.context_menu(CTX_MENU_KEY, desc, &self.state);
    }
}

fn run_context_menu_with_devtools(item_count: usize, viewport: Vec2) -> (Rect, bool) {
    let mut state = ContextMenuState::new();
    state.open_at(Vec2::new(200.0, 40.0), 1, None);
    let mut rt = AppRuntime::new(ContextMenuDevToolsApp { item_count, state }, viewport);
    rt.set_devtools_policy(DevToolsPolicy::Enabled);
    rt.invalidate();
    let _ = rt.frame(0.016);
    let rects = rt.context_menu_level_rects(CTX_MENU_KEY);
    let menu_rect = *rects.first().expect("root context menu rect");
    let has_scrollbar = rt
        .scroll_areas()
        .iter()
        .find(|a| a.viewport.intersects(&menu_rect))
        .is_some_and(|a| {
            rt.scrollbar_thumb_rect(a.id, ScrollbarAxis::Vertical)
                .is_some()
        });
    (menu_rect, has_scrollbar)
}

#[test]
fn context_menu_devtools_injection_three_tier_viewport_contract() {
    // 1. 短内容 + 高窗（1920x1080）：含注入的 Inspect Element 项后仍紧贴内容且无滚动条。
    let (short_rect, short_scroll) = run_context_menu_with_devtools(3, TALL_VP);
    assert!(
        short_rect.height() < 260.0,
        "short context menu must hug content tightly, got height={}",
        short_rect.height()
    );
    assert!(
        !short_scroll,
        "short context menu in tall viewport must not activate scrollbar"
    );

    // 2. 长内容 + 高窗（1920x1080）：突破 600dp 伸展并在超出安全区时激活滚动条。
    let (long_tall_rect, long_tall_scroll) = run_context_menu_with_devtools(40, TALL_VP);
    assert!(
        long_tall_rect.height() > 600.0,
        "long context menu in 1920x1080 must expand past 600dp, got height={}",
        long_tall_rect.height()
    );
    assert!(
        long_tall_rect.origin.y >= SAFE_MARGIN - 0.5
            && long_tall_rect.max().y <= TALL_VP.y - SAFE_MARGIN + 0.5,
        "long context menu with DevTools item must stay within tall safe viewport: {long_tall_rect:?}"
    );
    assert!(
        long_tall_scroll,
        "long context menu exceeding tall viewport must activate scrollbar"
    );

    // 3. 长内容 + 矮窗（1280x360）：注入 DevTools 项后绝不越界并激活滚动条。
    let (short_vp_rect, short_vp_scroll) = run_context_menu_with_devtools(40, SHORT_VP);
    assert!(
        short_vp_rect.origin.y >= SAFE_MARGIN - 0.5
            && short_vp_rect.max().y <= SHORT_VP.y - SAFE_MARGIN + 0.5,
        "short viewport context menu after DevTools injection must stay inside safe margins: {short_vp_rect:?}"
    );
    assert!(
        short_vp_scroll,
        "long context menu in 1280x360 must activate scrollbar"
    );
}

// ============================================================================
// 4. ViewBuilder::command_palette 三档视口契约
// ============================================================================

const CMD_PALETTE_KEY: u64 = 0x5780_0301;

struct CommandPaletteTierApp {
    state: CommandPaletteState,
}

impl CommandPaletteTierApp {
    fn with_count(count: usize) -> Self {
        let cmds: Vec<Command> = (0..count)
            .map(|i| Command::new(i as u64 + 1, format!("Command {i}"), "General"))
            .collect();
        let mut state = CommandPaletteState::new(cmds);
        state.open();
        Self { state }
    }
}

impl Application for CommandPaletteTierApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.command_palette(
            CMD_PALETTE_KEY,
            CommandPaletteDesc::new(Rect::ZERO),
            &self.state,
        );
    }
}

#[test]
fn command_palette_three_tier_viewport_contract() {
    // 1. 短内容 + 高窗（1920x1080）：紧贴内容自然高度，无多余留白且不激活滚动条。
    let mut short_rt = AppRuntime::new(CommandPaletteTierApp::with_count(3), TALL_VP);
    short_rt.invalidate();
    let _ = short_rt.frame(0.016);
    let short_bounds = short_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == CMD_PALETTE_KEY)
        .expect("short command palette overlay")
        .bounds;
    assert!(
        short_bounds.height() < 220.0,
        "short command palette must hug 3 rows tightly, got height={}",
        short_bounds.height()
    );
    let short_scroll = short_rt
        .scroll_areas()
        .iter()
        .find(|a| a.viewport.intersects(&short_bounds))
        .expect("short command palette scroll area");
    assert!(
        short_rt
            .scrollbar_thumb_rect(short_scroll.id, ScrollbarAxis::Vertical)
            .is_none(),
        "short command palette must not activate vertical scrollbar"
    );

    // 2. 长内容 + 高窗（1920x1080）：突破旧 360dp 与 600dp 限制并激活按需滚动条。
    let mut long_tall_rt = AppRuntime::new(CommandPaletteTierApp::with_count(40), TALL_VP);
    long_tall_rt.invalidate();
    let _ = long_tall_rt.frame(0.016);
    let long_tall_bounds = long_tall_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == CMD_PALETTE_KEY)
        .expect("long tall command palette overlay")
        .bounds;
    assert!(
        long_tall_bounds.height() > 600.0,
        "long command palette in 1920x1080 must expand past 600dp, got height={}",
        long_tall_bounds.height()
    );
    assert!(
        long_tall_bounds.origin.y >= SAFE_MARGIN - 0.5
            && long_tall_bounds.max().y <= TALL_VP.y - SAFE_MARGIN + 0.5,
        "long command palette must stay inside vertical safe viewport: {long_tall_bounds:?}"
    );
    let long_tall_scroll = long_tall_rt
        .scroll_areas()
        .iter()
        .find(|a| a.viewport.intersects(&long_tall_bounds))
        .expect("long tall command palette scroll area");
    assert!(
        long_tall_rt
            .scrollbar_thumb_rect(long_tall_scroll.id, ScrollbarAxis::Vertical)
            .is_some(),
        "long command palette exceeding tall viewport must activate vertical scrollbar"
    );

    // 3. 长内容 + 矮窗（1280x360）：严格钳制在安全区内零溢出并激活滚动条。
    let mut short_vp_rt = AppRuntime::new(CommandPaletteTierApp::with_count(40), SHORT_VP);
    short_vp_rt.invalidate();
    let _ = short_vp_rt.frame(0.016);
    let short_vp_bounds = short_vp_rt
        .overlays()
        .stack()
        .entries()
        .iter()
        .find(|e| e.node == CMD_PALETTE_KEY)
        .expect("short viewport command palette overlay")
        .bounds;
    assert!(
        short_vp_bounds.origin.y >= SAFE_MARGIN - 0.5
            && short_vp_bounds.max().y <= SHORT_VP.y - SAFE_MARGIN + 0.5,
        "short viewport command palette must stay inside safe margins: {short_vp_bounds:?}"
    );
    let short_vp_scroll = short_vp_rt
        .scroll_areas()
        .iter()
        .find(|a| a.viewport.intersects(&short_vp_bounds))
        .expect("short viewport command palette scroll area");
    assert!(
        short_vp_rt
            .scrollbar_thumb_rect(short_vp_scroll.id, ScrollbarAxis::Vertical)
            .is_some(),
        "long command palette in 1280x360 must activate vertical scrollbar"
    );
}

// ============================================================================
// 5. AppRuntime::track_search_box_overlay 三档视口契约（与控件层 place_adaptive_popup 一致）
// ============================================================================

struct DummyApp;

impl Application for DummyApp {
    type State = ();
    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }
    fn view(&mut self, _state: &Self::State, _view: &mut ViewBuilder<'_>) {}
}

fn make_search_desc(item_count: usize) -> SearchBoxDesc {
    let items: Vec<SearchItem> = (0..item_count)
        .map(|i| SearchItem::new(format!("s_{i}"), format!("Suggestion {i}")))
        .collect();
    let footer = InputDropdownFooter::new()
        .with_shortcuts(vec![InputDropdownShortcutItem::new("Select", "Enter")]);
    SearchBoxDesc::new(Rect::new(40.0, 24.0, 320.0, 32.0))
        .with_mode(SearchBoxMode::DropdownSuggest)
        .with_row_height(32.0)
        .with_items(items)
        .with_dropdown_footer(footer)
}

#[test]
fn track_search_box_overlay_matches_adaptive_placement_across_three_tiers() {
    let box_key = 0x5780_0401;

    // 1. 短内容 + 高窗（1920x1080）：贴合 3 行内容，底部在 260dp 内。
    let short_desc = make_search_desc(3);
    let mut short_state = SearchBoxState::new();
    short_state.open = true;
    let mut short_rt = AppRuntime::new(DummyApp, TALL_VP);
    short_rt.track_search_box_overlay(box_key, &short_desc, &mut short_state);
    assert!(
        short_state.dropdown_footer_keyboard_rect.width() > 0.0,
        "footer keyboard rect must be tracked"
    );
    assert!(
        short_state.dropdown_footer_keyboard_rect.max().y < 260.0,
        "short search box overlay must hug content tightly, got kb_bottom={}",
        short_state.dropdown_footer_keyboard_rect.max().y
    );

    // 2. 长内容 + 高窗（1920x1080）：突破旧 320dp 与 600dp 限制，与 place_adaptive_popup 严格对齐。
    let long_desc = make_search_desc(40);
    let mut long_tall_state = SearchBoxState::new();
    long_tall_state.open = true;
    let mut long_tall_rt = AppRuntime::new(DummyApp, TALL_VP);
    long_tall_rt.track_search_box_overlay(box_key, &long_desc, &mut long_tall_state);
    let tall_vp_rect = Rect::new(0.0, 0.0, TALL_VP.x, TALL_VP.y);
    let footer_h =
        unbound_widgets::compute_input_dropdown_footer_height(long_desc.dropdown_footer.as_ref());
    let natural_h = 40.0 * 32.0 + unbound_widgets::SEARCH_BOX_POPUP_PADDING * 2.0 + footer_h;
    let min_h =
        (3.0 * 32.0 + unbound_widgets::SEARCH_BOX_POPUP_PADDING * 2.0 + footer_h).min(natural_h);
    let expected_tall = place_adaptive_popup(
        long_desc.rect,
        Vec2::new(320.0, natural_h),
        Vec2::new(320.0, min_h),
        tall_vp_rect,
        Placement::BottomStart,
        SAFE_MARGIN,
    )
    .rect;
    assert!(
        expected_tall.height() > 600.0,
        "expected tall popup height must exceed 600dp"
    );
    assert!(
        long_tall_state.dropdown_footer_keyboard_rect.max().y > 600.0
            && long_tall_state.dropdown_footer_keyboard_rect.max().y <= expected_tall.max().y + 0.5,
        "long search box overlay in 1920x1080 must track adaptive height past 600dp: kb={:?} expected={expected_tall:?}",
        long_tall_state.dropdown_footer_keyboard_rect
    );

    // 3. 长内容 + 矮窗（1280x360）：严格钳制在安全区内零溢出。
    let mut short_vp_state = SearchBoxState::new();
    short_vp_state.open = true;
    let mut short_vp_rt = AppRuntime::new(DummyApp, SHORT_VP);
    short_vp_rt.track_search_box_overlay(box_key, &long_desc, &mut short_vp_state);
    assert!(
        short_vp_state.dropdown_footer_keyboard_rect.origin.y >= SAFE_MARGIN - 0.5
            && short_vp_state.dropdown_footer_keyboard_rect.max().y
                <= SHORT_VP.y - SAFE_MARGIN + 0.5,
        "short viewport search box overlay must stay inside safe margins: {:?}",
        short_vp_state.dropdown_footer_keyboard_rect
    );
}
