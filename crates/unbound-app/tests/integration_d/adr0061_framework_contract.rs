//! ADR-0061 应用框架层外部行为契约集成测试（工单 #515 / #516 / #517）。
//!
//! 基于 `AppRuntime` 无头运行时验证端到端外部契约与边界行为：
//! - #515：`ViewBuilder::canvas_draw_list` 单节点发射 1000+ `SolidRectRgba` 与 `ExternalImage`，
//!   断言 `UiWorld` / Taffy 节点数零增长、外部纹理句柄绑定与未注册句柄安全跳过；
//! - #516：`ViewBuilder::scroll_view_with_visibility` 隐藏策略、自定义 `14px / 4px -> 10px` 滚动条
//!   悬停/几何钩子、`intercept_track_click = true` 拦截空白滑道左键翻页但保留滑块拖拽、以及右键路由到指针事件；
//! - #517：2 级与 3 级 `ContextMenu` 子菜单悬停展开、右侧贴边左翻转、叶子项点击触发
//!   `AppEvent::ContextMenuAction` 与 `take_context_menu_activated_path` 并收起整链、同级切换关闭旧分支、
//!   按 `Escape` 与点击外部关闭全部层级。

use unbound_abi::RawNodeDesc;
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome,
    ExternalTextureHandle, Modifiers, ScrollViewConfig, ViewBuilder,
};
use unbound_gpu::data::{GpuPrimitiveInstance, PrimFlags, PrimType};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_widgets::Draw2dCommand;
use unbound_widgets::context_menu::{ContextClose, ContextMenuState};
use unbound_widgets::menu::{CONTEXT_MENU_ITEM_HEIGHT, MENU_PANEL_PADDING, MenuDesc, MenuItem};
use unbound_widgets::scroll::{
    ScrollBarStyle, ScrollBarVisibility, ScrollbarAxis, scrollbar_thumb_node, scrollbar_track_node,
};

// ============================================================================
// #515：ViewBuilder::canvas_draw_list 批绘制与外部纹理句柄绑定
// ============================================================================

const CANVAS_KEY: u64 = 0x5150_0001;
const UNREGISTERED_TEXTURE_HANDLE: u64 = 999_999;

struct CanvasBatchState {
    solid_count: usize,
    ready_handle: Option<ExternalTextureHandle>,
    emit_external_images: bool,
}

struct CanvasBatchApp;

impl Application for CanvasBatchApp {
    type State = CanvasBatchState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        CanvasBatchState {
            solid_count: 1,
            ready_handle: None,
            emit_external_images: false,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let mut commands = Vec::with_capacity(state.solid_count + 2);
        for idx in 0..state.solid_count {
            let col = (idx % 40) as f32;
            let row = (idx / 40) as f32;
            commands.push(Draw2dCommand::solid_rect_rgba(
                Rect::new(col * 16.0, row * 12.0, 12.0, 8.0),
                [(idx % 256) as u8, 120, 220, 255],
                2.0,
            ));
        }
        if state.emit_external_images {
            if let Some(handle) = state.ready_handle {
                commands.push(Draw2dCommand::external_image(
                    Rect::new(10.0, 10.0, 64.0, 64.0),
                    handle.0,
                    [0.0, 0.0, 1.0, 1.0],
                    4.0,
                    1.0,
                ));
            }
            // 未注册的外部纹理句柄必须被安全跳过，不得崩溃或绑定伪造槽位。
            commands.push(Draw2dCommand::external_image(
                Rect::new(90.0, 10.0, 64.0, 64.0),
                UNREGISTERED_TEXTURE_HANDLE,
                [0.0, 0.0, 1.0, 1.0],
                4.0,
                1.0,
            ));
        }

        ui.canvas_draw_list(CANVAS_KEY, Some(Vec2::new(720.0, 480.0)), commands);
    }
}

#[test]
fn canvas_draw_list_1000_plus_items_zero_taffy_growth_and_external_texture_binding() {
    let mut rt = AppRuntime::new(CanvasBatchApp, Vec2::new(800.0, 600.0));
    rt.frame(1.0 / 60.0);
    let baseline_world_nodes = rt.world().len();

    // 注册并提交一张就绪外部纹理至 Bindless 槽位 77。
    let ready_handle = rt
        .asset_hub_mut()
        .upload_external_rgba8(8, 8, true, vec![255u8; 8 * 8 * 4]);
    rt.asset_hub_mut()
        .commit_external_texture_slot(ready_handle, Ok(77));

    // 将单节点命令规模扩展到 1200 个实心矩形 + 2 个外部纹理（1 个就绪 + 1 个未注册）。
    {
        let st = rt.state_mut();
        st.solid_count = 1200;
        st.ready_handle = Some(ready_handle);
        st.emit_external_images = true;
    }
    rt.invalidate();
    rt.frame(1.0 / 60.0);

    // 1. Taffy / UiWorld 节点数必须零增长。
    assert_eq!(
        rt.world().len(),
        baseline_world_nodes,
        "expanding canvas_draw_list from 1 to 1202 commands must not allocate extra layout nodes"
    );

    // 2. 场景中必须发射至少 1200 个直接 RGBA8 矩形图元。
    let scene = rt.scene();
    let direct_rgba_count = scene
        .primitives
        .iter()
        .filter(|prim| {
            let (ty, _, flags) = GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags);
            ty == PrimType::RoundedRect && (flags & PrimFlags::DIRECT_RGBA_FILL.bits()) != 0
        })
        .count();
    assert_eq!(
        direct_rgba_count, 1200,
        "all 1200 SolidRectRgba commands must be emitted into the scene"
    );

    // 3. 仅已就绪的外部纹理发射 PrimType::Image 且槽位绑定为 77，未注册句柄被安全跳过。
    let image_prims: Vec<&GpuPrimitiveInstance> = scene
        .primitives
        .iter()
        .filter(|prim| prim.prim_type() == PrimType::Image)
        .collect();
    assert_eq!(
        image_prims.len(),
        1,
        "only the registered ready external texture must emit an Image primitive"
    );
    assert_eq!(image_prims[0].border_token_or_tex, 77);
}

// ============================================================================
// #516：scroll_view_with_visibility 显隐、人机厚度、宿主钩子与右键路由
// ============================================================================

const SCROLL_KEY: u64 = 0x5160_0010;

struct ScrollContractState {
    visibility: ScrollBarVisibility,
    style: ScrollBarStyle,
    right_downs: Vec<(Vec2, Option<u64>)>,
    right_ups: Vec<(Vec2, Option<u64>)>,
    ctx_hovered_snapshot: bool,
    ctx_track_snapshot: Option<Rect>,
    ctx_thumb_snapshot: Option<Rect>,
}

struct ScrollContractApp {
    initial_visibility: ScrollBarVisibility,
    initial_style: ScrollBarStyle,
}

impl Application for ScrollContractApp {
    type State = ScrollContractState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ScrollContractState {
            visibility: self.initial_visibility,
            style: self.initial_style,
            right_downs: Vec::new(),
            right_ups: Vec::new(),
            ctx_hovered_snapshot: false,
            ctx_track_snapshot: None,
            ctx_thumb_snapshot: None,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        state.ctx_hovered_snapshot = ctx.is_scrollbar_hovered(SCROLL_KEY);
        state.ctx_track_snapshot = ctx.scrollbar_track_rect(SCROLL_KEY, ScrollbarAxis::Vertical);
        state.ctx_thumb_snapshot = ctx.scrollbar_thumb_rect(SCROLL_KEY, ScrollbarAxis::Vertical);
        match event {
            AppEvent::PointerDown {
                pos,
                target,
                button: PointerButton::Right,
                ..
            } => {
                state.right_downs.push((pos, target));
                EventOutcome::new(DirtyFlags::NONE)
            }
            AppEvent::PointerUp {
                pos,
                target,
                button: PointerButton::Right,
            } => {
                state.right_ups.push((pos, target));
                EventOutcome::new(DirtyFlags::NONE)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let scroll_desc = RawNodeDesc::container().size(320.0, 220.0);
        ui.scroll_view(
            SCROLL_KEY,
            ScrollViewConfig::vertical()
                .layout(scroll_desc)
                .visibility(state.visibility)
                .style(state.style),
            |inner| {
                // 填充远超视口高度的子内容，确保稳定溢出。
                for idx in 0..24u64 {
                    inner.container(
                        0x5160_1000 + idx,
                        RawNodeDesc::container().size(280.0, 48.0),
                        |_| {},
                    );
                }
            },
        );
    }
}

/// 在场景图元中定位与给定滑块命中矩形重叠且高度相近的可见滑块图元宽度。
fn find_visible_thumb_width(primitives: &[GpuPrimitiveInstance], thumb_hit: Rect) -> Option<f32> {
    primitives
        .iter()
        .filter(|prim| {
            prim.prim_type() == PrimType::RoundedRect
                && prim.opacity() > 0.0
                && prim.size[0] > 0.0
                && (prim.size[1] - thumb_hit.height()).abs() < 4.0
                && prim.local_pos[0] >= thumb_hit.origin.x - 1.0
                && prim.local_pos[0] + prim.size[0] <= thumb_hit.max().x + 1.0
                && (prim.local_pos[1] - thumb_hit.origin.y).abs() < 4.0
        })
        .map(|prim| prim.size[0])
        .min_by(f32::total_cmp)
}

#[test]
fn scroll_view_hidden_visibility_emits_no_scrollbar() {
    let custom_style = ScrollBarStyle::new()
        .with_hit_width(14.0)
        .with_idle_thumb_thickness(4.0)
        .with_expanded_thumb_thickness(10.0)
        .with_intercept_track_click(true);

    let mut rt = AppRuntime::new(
        ScrollContractApp {
            initial_visibility: ScrollBarVisibility::Hidden,
            initial_style: custom_style,
        },
        Vec2::new(640.0, 480.0),
    );
    rt.frame(1.0 / 60.0);

    assert!(
        rt.scrollbar_track_rect(SCROLL_KEY, ScrollbarAxis::Vertical)
            .is_none()
    );
    assert!(
        rt.scrollbar_thumb_rect(SCROLL_KEY, ScrollbarAxis::Vertical)
            .is_none()
    );
    assert!(!rt.is_scrollbar_hovered(SCROLL_KEY));

    let track_node = scrollbar_track_node(SCROLL_KEY, ScrollbarAxis::Vertical);
    let thumb_node = scrollbar_thumb_node(SCROLL_KEY, ScrollbarAxis::Vertical);
    assert!(
        !rt.scene()
            .regions
            .iter()
            .any(|hit| hit.node == track_node || hit.node == thumb_node),
        "Hidden scrollbar visibility must not register track or thumb hit regions"
    );
}

#[test]
fn scroll_view_custom_style_hooks_intercept_track_click_thumb_drag_and_right_click() {
    let custom_style = ScrollBarStyle::new()
        .with_hit_width(14.0)
        .with_idle_thumb_thickness(4.0)
        .with_expanded_thumb_thickness(10.0)
        .with_intercept_track_click(true);

    let mut rt = AppRuntime::new(
        ScrollContractApp {
            initial_visibility: ScrollBarVisibility::Auto,
            initial_style: custom_style,
        },
        Vec2::new(640.0, 480.0),
    );
    rt.frame(1.0 / 60.0);

    // 1. 静止态几何钩子校验：热区 14px，未悬停，可见滑块厚度约 4px。
    let track = rt
        .scrollbar_track_rect(SCROLL_KEY, ScrollbarAxis::Vertical)
        .expect("overflowing Auto scroll view must expose vertical track rect");
    let thumb = rt
        .scrollbar_thumb_rect(SCROLL_KEY, ScrollbarAxis::Vertical)
        .expect("overflowing Auto scroll view must expose vertical thumb rect");
    assert!((track.width() - 14.0).abs() < 0.5);
    assert!((thumb.width() - 14.0).abs() < 0.5);
    assert!(track.contains_rect(&thumb));
    assert!(!rt.is_scrollbar_hovered(SCROLL_KEY));

    let idle_thumb_w = find_visible_thumb_width(&rt.scene().primitives, thumb)
        .expect("idle scrollbar must emit a visible thumb primitive");
    assert!(
        (idle_thumb_w - 4.0).abs() < 0.5,
        "expected idle thumb width ~4.0, got {idle_thumb_w}"
    );

    // 2. 指针悬停到滚动条：is_scrollbar_hovered 变 true（含 AppContext 快照），滑块展开至 ~10px。
    let thumb_center = Vec2::new(
        thumb.origin.x + thumb.width() * 0.5,
        thumb.origin.y + thumb.height() * 0.5,
    );
    rt.pointer_move(thumb_center);
    rt.frame(1.0 / 60.0);

    assert!(rt.is_scrollbar_hovered(SCROLL_KEY));
    assert!(rt.state().ctx_hovered_snapshot);
    assert_eq!(rt.state().ctx_track_snapshot, Some(track));
    assert_eq!(rt.state().ctx_thumb_snapshot, Some(thumb));

    let expanded_thumb_w = find_visible_thumb_width(&rt.scene().primitives, thumb)
        .expect("hovered scrollbar must emit an expanded visible thumb primitive");
    assert!(
        (expanded_thumb_w - 10.0).abs() < 0.5,
        "expected expanded thumb width ~10.0, got {expanded_thumb_w}"
    );
    assert!(expanded_thumb_w > idle_thumb_w);

    // 3. intercept_track_click = true：左键点击滑块下方空白滑道不触发内部翻页。
    let blank_track_pos = Vec2::new(
        track.origin.x + track.width() * 0.5,
        (thumb.max().y + track.max().y) * 0.5,
    );
    assert!(track.contains_point(blank_track_pos));
    assert!(!thumb.contains_point(blank_track_pos));

    rt.pointer_move(blank_track_pos);
    rt.pointer_down(blank_track_pos, PointerButton::Left);
    rt.pointer_up(blank_track_pos, PointerButton::Left);
    rt.frame(0.5);
    assert!(
        rt.context().scroll_offset(SCROLL_KEY).y.abs() < 1e-3,
        "blank track left-click must not scroll when intercept_track_click is true"
    );

    // 4. 右键点击空白滑道与滑块：均应正常路由到 AppEvent::PointerDown / PointerUp（Right）。
    rt.pointer_move(blank_track_pos);
    rt.pointer_down(blank_track_pos, PointerButton::Right);
    rt.pointer_up(blank_track_pos, PointerButton::Right);

    rt.pointer_move(thumb_center);
    rt.pointer_down(thumb_center, PointerButton::Right);
    rt.pointer_up(thumb_center, PointerButton::Right);
    rt.frame(1.0 / 60.0);

    let track_node = scrollbar_track_node(SCROLL_KEY, ScrollbarAxis::Vertical);
    let thumb_node = scrollbar_thumb_node(SCROLL_KEY, ScrollbarAxis::Vertical);
    assert!(
        rt.state()
            .right_downs
            .iter()
            .any(|(_, t)| *t == Some(track_node)),
        "right-click down on scrollbar track must route to AppEvent::PointerDown: {:?}",
        rt.state().right_downs
    );
    assert!(
        rt.state()
            .right_downs
            .iter()
            .any(|(_, t)| *t == Some(thumb_node)),
        "right-click down on scrollbar thumb must route to AppEvent::PointerDown: {:?}",
        rt.state().right_downs
    );
    assert!(
        rt.state()
            .right_ups
            .iter()
            .any(|(_, t)| *t == Some(track_node)),
        "right-click up on scrollbar track must route to AppEvent::PointerUp: {:?}",
        rt.state().right_ups
    );
    assert!(
        rt.state()
            .right_ups
            .iter()
            .any(|(_, t)| *t == Some(thumb_node)),
        "right-click up on scrollbar thumb must route to AppEvent::PointerUp: {:?}",
        rt.state().right_ups
    );

    // 步骤 4 右键未消费 ContextMenu 事件，在 DevToolsAccessPolicy::AlwaysEnabled 默认策略下会打开 SystemOnly 兜底菜单，
    // 先按 Escape 关闭该菜单，避免步骤 5 首次左键按下被用于关闭浮层。
    rt.key(AppKey::Escape, true, Modifiers::default());
    rt.frame(1.0 / 60.0);

    // 5. 滑块左键拖拽在 intercept_track_click = true 下依然生效。
    rt.pointer_move(thumb_center);
    rt.pointer_down(thumb_center, PointerButton::Left);
    rt.pointer_move(Vec2::new(thumb_center.x, thumb_center.y + 60.0));
    rt.frame(1.0 / 60.0);
    rt.pointer_up(
        Vec2::new(thumb_center.x, thumb_center.y + 60.0),
        PointerButton::Left,
    );
    rt.frame(1.0 / 60.0);

    assert!(
        rt.context().scroll_offset(SCROLL_KEY).y > 10.0,
        "native thumb drag must still advance scroll offset when intercept_track_click is true"
    );
}

// ============================================================================
// #517：级联右键子菜单（2 级与 3 级）无头端到端契约
// ============================================================================

const MENU_OWNER_KEY: u64 = 0x5170_0010;
const MENU_TARGET_KEY: u64 = 0x5170_0011;

struct ContextMenuContractState {
    menu_state: ContextMenuState,
    activated_events: Vec<(u64, Vec<usize>)>,
    polled_paths: Vec<Option<Vec<usize>>>,
    second_poll_was_none: bool,
}

struct ContextMenuContractApp;

impl ContextMenuContractApp {
    fn build_items() -> Vec<MenuItem> {
        vec![
            // [0] 顶层叶子项
            MenuItem::action("Cut"),
            // [1] 2 级 + 3 级嵌套分支
            MenuItem::action("Transform").with_submenu(vec![
                MenuItem::action("Rotate 90"),
                MenuItem::action("Align")
                    .with_submenu(vec![MenuItem::action("Left"), MenuItem::action("Center")]),
            ]),
            // [2] 同级 2 级分支
            MenuItem::action("Export").with_submenu(vec![MenuItem::action("PNG")]),
        ]
    }
}

impl Application for ContextMenuContractApp {
    type State = ContextMenuContractState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ContextMenuContractState {
            menu_state: ContextMenuState::new(),
            activated_events: Vec::new(),
            polled_paths: Vec::new(),
            second_poll_was_none: false,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::ContextMenuAction { menu, path } => {
                state.activated_events.push((menu, path));
                let first_poll = ctx.take_context_menu_activated_path(menu);
                let second_poll = ctx.take_context_menu_activated_path(menu);
                state.polled_paths.push(first_poll);
                state.second_poll_was_none = second_poll.is_none();
                state.menu_state.close(ContextClose::Selection);
                EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT)
            }
            AppEvent::OverlayDismissed { node } if node == MENU_OWNER_KEY => {
                state.menu_state.close(ContextClose::Escape);
                EventOutcome::new(DirtyFlags::LAYOUT | DirtyFlags::PAINT)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        // 挂载右键菜单的宿主锚点容器，防止 OverlayManager 按未见锚点裁剪孤儿浮层。
        ui.container(
            MENU_TARGET_KEY,
            RawNodeDesc::container().size(800.0, 600.0),
            |_| {},
        );
        let items = Self::build_items();
        let desc = MenuDesc::context_menu(Rect::new(0.0, 0.0, 180.0, 140.0), items);
        ui.context_menu(MENU_OWNER_KEY, desc, &state.menu_state);
    }
}

/// 计算上下文菜单面板内第 `row_index` 行的中心点坐标。
fn menu_row_center(panel_rect: Rect, row_index: usize) -> Vec2 {
    Vec2::new(
        panel_rect.origin.x + panel_rect.width() * 0.5,
        panel_rect.origin.y
            + MENU_PANEL_PADDING
            + (row_index as f32 + 0.5) * CONTEXT_MENU_ITEM_HEIGHT,
    )
}

#[test]
fn context_menu_3_level_hover_expand_activate_leaf_and_collapse_chain() {
    let mut rt = AppRuntime::new(ContextMenuContractApp, Vec2::new(800.0, 600.0));
    rt.state_mut()
        .menu_state
        .open_at(Vec2::new(100.0, 100.0), MENU_TARGET_KEY, None);
    rt.invalidate();
    rt.frame(1.0 / 60.0);

    let levels_root = rt.context_menu_level_rects(MENU_OWNER_KEY);
    assert_eq!(
        levels_root.len(),
        1,
        "initially only root menu level is open"
    );

    // 悬停顶层 [1] "Transform" -> 展开第 2 级子菜单。
    let row_transform = menu_row_center(levels_root[0], 1);
    rt.pointer_move(row_transform);
    rt.frame(1.0 / 60.0);

    assert_eq!(
        rt.context_menu_open_submenu_path(MENU_OWNER_KEY),
        Some([1usize].as_slice())
    );
    let levels_2 = rt.context_menu_level_rects(MENU_OWNER_KEY);
    assert_eq!(levels_2.len(), 2);
    assert!(
        levels_2[1].origin.x >= levels_2[0].max().x - 1.0,
        "level 1 submenu must expand to the right when space allows: {levels_2:?}"
    );

    // 悬停第 2 级 [1, 1] "Align" -> 展开第 3 级子菜单。
    let row_align = menu_row_center(levels_2[1], 1);
    rt.pointer_move(row_align);
    rt.frame(1.0 / 60.0);

    assert_eq!(
        rt.context_menu_open_submenu_path(MENU_OWNER_KEY),
        Some([1usize, 1].as_slice())
    );
    let levels_3 = rt.context_menu_level_rects(MENU_OWNER_KEY);
    assert_eq!(levels_3.len(), 3);

    // 点击第 3 级叶子项 [1, 1, 1] "Center" -> 触发 ContextMenuAction 并收起整条菜单链。
    let leaf_center = menu_row_center(levels_3[2], 1);
    rt.pointer_move(leaf_center);
    rt.pointer_down(leaf_center, PointerButton::Left);
    rt.pointer_up(leaf_center, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    assert_eq!(
        rt.state().activated_events,
        vec![(MENU_OWNER_KEY, vec![1, 1, 1])],
        "clicking level-3 leaf must emit ContextMenuAction with full path [1, 1, 1]"
    );
    assert_eq!(
        rt.state().polled_paths,
        vec![Some(vec![1, 1, 1])],
        "take_context_menu_activated_path must return the activated path"
    );
    assert!(
        rt.state().second_poll_was_none,
        "take_context_menu_activated_path must consume the stored path on first read"
    );
    assert!(!rt.state().menu_state.is_open());
    assert!(rt.context_menu_level_rects(MENU_OWNER_KEY).is_empty());
    assert!(rt.context_menu_open_submenu_path(MENU_OWNER_KEY).is_none());
}

#[test]
fn context_menu_submenu_flips_left_near_right_viewport_edge() {
    let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);
    let mut rt = AppRuntime::new(ContextMenuContractApp, viewport.size);
    rt.state_mut()
        .menu_state
        .open_at(Vec2::new(740.0, 100.0), MENU_TARGET_KEY, None);
    rt.invalidate();
    rt.frame(1.0 / 60.0);

    let levels_root = rt.context_menu_level_rects(MENU_OWNER_KEY);
    assert_eq!(levels_root.len(), 1);

    // 悬停 [1] "Transform"，因右侧空间不足应自动向左翻转并留在视口内。
    rt.pointer_move(menu_row_center(levels_root[0], 1));
    rt.frame(1.0 / 60.0);

    let levels_2 = rt.context_menu_level_rects(MENU_OWNER_KEY);
    assert_eq!(levels_2.len(), 2);
    assert!(
        levels_2[1].max().x <= levels_2[0].origin.x + 1.0,
        "submenu near right edge must flip to the left of root panel: {levels_2:?}"
    );
    assert!(viewport.contains_rect(&levels_2[0]));
    assert!(viewport.contains_rect(&levels_2[1]));
}

#[test]
fn context_menu_hovering_sibling_closes_old_submenu_and_switches_branch() {
    let mut rt = AppRuntime::new(ContextMenuContractApp, Vec2::new(800.0, 600.0));
    rt.state_mut()
        .menu_state
        .open_at(Vec2::new(100.0, 100.0), MENU_TARGET_KEY, None);
    rt.invalidate();
    rt.frame(1.0 / 60.0);

    // 先展开到 3 级：[1] -> [1, 1]。
    let root_rect = rt.context_menu_level_rects(MENU_OWNER_KEY)[0];
    rt.pointer_move(menu_row_center(root_rect, 1));
    rt.frame(1.0 / 60.0);
    let level1_rect = rt.context_menu_level_rects(MENU_OWNER_KEY)[1];
    rt.pointer_move(menu_row_center(level1_rect, 1));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.context_menu_level_rects(MENU_OWNER_KEY).len(), 3);

    // 移回顶层同级子菜单项 [2] "Export"：关闭旧 3 级分支并展开新 2 级分支。
    rt.pointer_move(menu_row_center(root_rect, 2));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        rt.context_menu_open_submenu_path(MENU_OWNER_KEY),
        Some([2usize].as_slice())
    );
    assert_eq!(rt.context_menu_level_rects(MENU_OWNER_KEY).len(), 2);

    // 移回顶层叶子项 [0] "Cut"：关闭所有已展开子菜单，仅保留根菜单。
    rt.pointer_move(menu_row_center(root_rect, 0));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.context_menu_level_rects(MENU_OWNER_KEY).len(), 1);
    assert!(
        rt.context_menu_open_submenu_path(MENU_OWNER_KEY)
            .is_none_or(<[usize]>::is_empty),
        "hovering a root leaf must close any open submenu"
    );
}

#[test]
fn context_menu_escape_and_click_outside_dismiss_all_levels() {
    let mut rt = AppRuntime::new(ContextMenuContractApp, Vec2::new(800.0, 600.0));

    // 场景 1：展开 3 级子菜单后按 Escape 关闭全部层级。
    rt.state_mut()
        .menu_state
        .open_at(Vec2::new(120.0, 120.0), MENU_TARGET_KEY, None);
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    let root_rect = rt.context_menu_level_rects(MENU_OWNER_KEY)[0];
    rt.pointer_move(menu_row_center(root_rect, 1));
    rt.frame(1.0 / 60.0);
    let level1_rect = rt.context_menu_level_rects(MENU_OWNER_KEY)[1];
    rt.pointer_move(menu_row_center(level1_rect, 1));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.context_menu_level_rects(MENU_OWNER_KEY).len(), 3);

    rt.key(AppKey::Escape, true, Modifiers::default());
    rt.frame(1.0 / 60.0);
    assert!(!rt.state().menu_state.is_open());
    assert!(rt.context_menu_level_rects(MENU_OWNER_KEY).is_empty());
    assert!(rt.context_menu_open_submenu_path(MENU_OWNER_KEY).is_none());

    // 场景 2：重新展开 3 级子菜单后左键点击所有面板外部区域，关闭全部层级。
    rt.state_mut()
        .menu_state
        .open_at(Vec2::new(120.0, 120.0), MENU_TARGET_KEY, None);
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    let root_rect = rt.context_menu_level_rects(MENU_OWNER_KEY)[0];
    rt.pointer_move(menu_row_center(root_rect, 1));
    rt.frame(1.0 / 60.0);
    let level1_rect = rt.context_menu_level_rects(MENU_OWNER_KEY)[1];
    rt.pointer_move(menu_row_center(level1_rect, 1));
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.context_menu_level_rects(MENU_OWNER_KEY).len(), 3);

    let outside = Vec2::new(12.0, 12.0);
    rt.pointer_move(outside);
    rt.pointer_down(outside, PointerButton::Left);
    rt.pointer_up(outside, PointerButton::Left);
    rt.frame(1.0 / 60.0);

    assert!(!rt.state().menu_state.is_open());
    assert!(rt.context_menu_level_rects(MENU_OWNER_KEY).is_empty());
    assert!(rt.context_menu_open_submenu_path(MENU_OWNER_KEY).is_none());
}

// ============================================================================
// #541：CanvasDrawList 深层嵌套与浮层 Z 序防遮挡 + AssetImage 解析
// ============================================================================

const DEEP_ANCHOR_KEY: u64 = 0x5410_0001;
const DEEP_MAIN_CANVAS_KEY: u64 = 0x5410_0002;
const DEEP_OVERLAY_KEY: u64 = 0x5410_0003;
const DEEP_OVERLAY_CANVAS_KEY: u64 = 0x5410_0004;
const ASSET_CANVAS_KEY: u64 = 0x5410_0010;

fn build_nested_filled_containers(
    ui: &mut ViewBuilder<'_>,
    base_key: u64,
    remaining_depth: usize,
    fill_token: u32,
    inner_size: Vec2,
    leaf: impl FnOnce(&mut ViewBuilder<'_>),
) {
    if remaining_depth == 0 {
        leaf(ui);
        return;
    }
    let desc = if remaining_depth == 1 {
        RawNodeDesc::container()
            .size(inner_size.x, inner_size.y)
            .fill(fill_token)
    } else {
        RawNodeDesc::container().fill(fill_token)
    };
    ui.container(base_key + remaining_depth as u64, desc, |child| {
        build_nested_filled_containers(
            child,
            base_key,
            remaining_depth - 1,
            fill_token,
            inner_size,
            leaf,
        );
    });
}

struct DeepNestedCanvasApp;

impl Application for DeepNestedCanvasApp {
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

    fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let main_fill = u32::from(unbound_theme::Token::SURFACE.raw());
        let overlay_fill = u32::from(unbound_theme::Token::SURFACE_RAISED.raw());

        ui.container(
            DEEP_ANCHOR_KEY,
            RawNodeDesc::container().size(40.0, 24.0).fill(main_fill),
            |_| {},
        );

        // 主树 7 层带 .fill(...) 容器嵌套挂载 canvas_draw_list_with_layout
        build_nested_filled_containers(
            ui,
            0x5410_1000,
            7,
            main_fill,
            Vec2::new(220.0, 130.0),
            |inner| {
                inner.canvas_draw_list_with_layout(
                    DEEP_MAIN_CANVAS_KEY,
                    RawNodeDesc::container().size(180.0, 90.0),
                    Some(Vec2::new(180.0, 90.0)),
                    vec![Draw2dCommand::solid_rect_rgba(
                        Rect::new(4.0, 4.0, 40.0, 24.0),
                        [210, 40, 60, 255],
                        2.0,
                    )],
                );
            },
        );

        // 浮层（OverlayEntry::popover）内 6 层带 .fill(...) 容器嵌套挂载 canvas_draw_list_with_layout
        ui.overlay_layer(
            DEEP_OVERLAY_KEY,
            unbound_widgets::overlay::OverlayEntry::popover(
                DEEP_OVERLAY_KEY,
                unbound_widgets::overlay::OverlayAnchor::Mounted(
                    unbound_widgets::overlay::MountedKey::from_raw(DEEP_ANCHOR_KEY),
                ),
                Rect::new(320.0, 120.0, 260.0, 180.0),
            ),
            |ov| {
                build_nested_filled_containers(
                    ov,
                    0x5410_2000,
                    6,
                    overlay_fill,
                    Vec2::new(190.0, 110.0),
                    |inner| {
                        inner.canvas_draw_list_with_layout(
                            DEEP_OVERLAY_CANVAS_KEY,
                            RawNodeDesc::container().size(160.0, 80.0),
                            Some(Vec2::new(160.0, 80.0)),
                            vec![Draw2dCommand::solid_rect_rgba(
                                Rect::new(6.0, 6.0, 44.0, 28.0),
                                [30, 180, 95, 255],
                                3.0,
                            )],
                        );
                    },
                );
            },
        );
    }
}

#[test]
fn canvas_draw_list_deep_nesting_and_overlay_z_exceeds_parent_box_surface() {
    let mut rt = AppRuntime::new(DeepNestedCanvasApp, Vec2::new(800.0, 600.0));
    rt.frame(1.0 / 60.0);

    let primitives = &rt.scene().primitives;

    let main_parent_box = primitives
        .iter()
        .find(|prim| {
            let (ty, _, flags) = GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags);
            ty == PrimType::RoundedRect
                && (flags & PrimFlags::DIRECT_RGBA_FILL.bits()) == 0
                && prim.size == [220.0, 130.0]
        })
        .expect("main tree parent BoxSurface primitive must be emitted");

    let main_rgba_packed = unbound_gpu::pack_rgba8([210, 40, 60, 255]);
    let main_draw_prim = primitives
        .iter()
        .find(|prim| {
            let (ty, _, flags) = GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags);
            ty == PrimType::RoundedRect
                && (flags & PrimFlags::DIRECT_RGBA_FILL.bits()) != 0
                && prim.fill_token_or_uv == main_rgba_packed
        })
        .expect("main tree CanvasDrawList DIRECT_RGBA_FILL primitive must be emitted");

    assert!(
        main_draw_prim.depth_u16() > main_parent_box.depth_u16(),
        "main tree CanvasDrawList z ({}) must strictly exceed parent BoxSurface z ({})",
        main_draw_prim.depth_u16(),
        main_parent_box.depth_u16()
    );

    let overlay_parent_box = primitives
        .iter()
        .find(|prim| {
            let (ty, _, flags) = GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags);
            ty == PrimType::RoundedRect
                && (flags & PrimFlags::DIRECT_RGBA_FILL.bits()) == 0
                && prim.size == [190.0, 110.0]
        })
        .expect("overlay tree parent BoxSurface primitive must be emitted");

    let overlay_rgba_packed = unbound_gpu::pack_rgba8([30, 180, 95, 255]);
    let overlay_draw_prim = primitives
        .iter()
        .find(|prim| {
            let (ty, _, flags) = GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags);
            ty == PrimType::RoundedRect
                && (flags & PrimFlags::DIRECT_RGBA_FILL.bits()) != 0
                && prim.fill_token_or_uv == overlay_rgba_packed
        })
        .expect("overlay tree CanvasDrawList DIRECT_RGBA_FILL primitive must be emitted");

    assert!(
        overlay_draw_prim.depth_u16() > overlay_parent_box.depth_u16(),
        "overlay CanvasDrawList z ({}) must strictly exceed overlay parent BoxSurface z ({})",
        overlay_draw_prim.depth_u16(),
        overlay_parent_box.depth_u16()
    );
    assert!(
        overlay_parent_box.depth_u16() > main_draw_prim.depth_u16(),
        "overlay parent BoxSurface z ({}) must exceed main tree CanvasDrawList z ({})",
        overlay_parent_box.depth_u16(),
        main_draw_prim.depth_u16()
    );
}

fn test_png_bytes(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&vec![180u8; (width * height * 4) as usize])
            .unwrap();
    }
    bytes
}

struct AssetImageCanvasState {
    asset_id: Option<unbound_asset::AssetId>,
}

struct AssetImageCanvasApp;

impl Application for AssetImageCanvasApp {
    type State = AssetImageCanvasState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        AssetImageCanvasState { asset_id: None }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let fill_token = u32::from(unbound_theme::Token::SURFACE.raw());
        build_nested_filled_containers(
            ui,
            0x5410_3000,
            6,
            fill_token,
            Vec2::new(200.0, 120.0),
            |inner| {
                inner.canvas_draw_list_with_layout(
                    ASSET_CANVAS_KEY,
                    RawNodeDesc::container().size(160.0, 90.0),
                    Some(Vec2::new(160.0, 90.0)),
                    {
                        let mut commands = Vec::new();
                        if let Some(asset_id) = state.asset_id {
                            commands.push(Draw2dCommand::asset_image(
                                Rect::new(8.0, 8.0, 64.0, 48.0),
                                u64::from(asset_id.0),
                                [0.0, 0.0, 1.0, 1.0],
                                4.0,
                                1.0,
                            ));
                        }
                        // 未注册资产编号必须安全跳过，不得发射伪造图像图元。
                        commands.push(Draw2dCommand::asset_image(
                            Rect::new(80.0, 8.0, 32.0, 32.0),
                            u64::from(u32::MAX - 1),
                            [0.0, 0.0, 1.0, 1.0],
                            0.0,
                            1.0,
                        ));
                        commands
                    },
                );
            },
        );
    }
}

#[test]
fn canvas_draw_list_asset_image_resolves_after_ready_above_parent_background() {
    let mut rt = AppRuntime::new(AssetImageCanvasApp, Vec2::new(640.0, 480.0));
    let asset_id = rt.asset_hub_mut().request_png(test_png_bytes(8, 8));
    rt.state_mut().asset_id = Some(asset_id);
    rt.invalidate();

    let mut ready = false;
    for _ in 0..400 {
        rt.frame(1.0 / 60.0);
        if matches!(
            rt.asset_hub().residency(asset_id),
            Some(unbound_app::AssetResidency::Ready { .. })
        ) {
            ready = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(
        ready,
        "PNG asset {:?} must become Ready: {:?}",
        asset_id,
        rt.asset_hub().failures()
    );

    rt.invalidate();
    rt.frame(1.0 / 60.0);

    let primitives = &rt.scene().primitives;
    let parent_box = primitives
        .iter()
        .find(|prim| {
            let (ty, _, flags) = GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags);
            ty == PrimType::RoundedRect
                && (flags & PrimFlags::DIRECT_RGBA_FILL.bits()) == 0
                && prim.size == [200.0, 120.0]
        })
        .expect("parent BoxSurface primitive must be emitted");

    let image_prims: Vec<&GpuPrimitiveInstance> = primitives
        .iter()
        .filter(|prim| prim.prim_type() == PrimType::Image)
        .collect();
    assert_eq!(
        image_prims.len(),
        1,
        "only the ready AssetImage must emit a PrimType::Image primitive"
    );
    assert_eq!(image_prims[0].size, [64.0, 48.0]);
    assert!(
        image_prims[0].depth_u16() > parent_box.depth_u16(),
        "AssetImage z ({}) must strictly exceed parent BoxSurface z ({})",
        image_prims[0].depth_u16(),
        parent_box.depth_u16()
    );
}

#[derive(Default)]
struct ScrollbarRegressionState {
    pointer_down_targets: Vec<Option<u64>>,
    drag_end_count: usize,
    click_targets: Vec<u64>,
    overlay_open: bool,
    synthesize_scrollbar: bool,
}

struct ScrollbarRegressionApp;

const REG_SCROLL_KEY: u64 = 0x5245_475F_5343_524C;
const REG_CUSTOM_BAR_KEY: u64 = 0x5245_475F_4355_5354;
const REG_PORTAL_KEY: u64 = 0x5245_475F_504F_5254;

impl Application for ScrollbarRegressionApp {
    type State = ScrollbarRegressionState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        ScrollbarRegressionState {
            synthesize_scrollbar: true,
            ..Default::default()
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::PointerDown { target, .. } => state.pointer_down_targets.push(target),
            AppEvent::DragEnd { .. } => state.drag_end_count += 1,
            AppEvent::Click { node, .. } => state.click_targets.push(node),
            _ => {}
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let viewport = Rect::new(0.0, 0.0, 320.0, 200.0);
        let area = unbound_widgets::ScrollableArea::vertical(
            REG_SCROLL_KEY,
            viewport,
            1000.0,
            unbound_widgets::ScrollPersistence::Ephemeral,
        )
        .with_visibility(ScrollBarVisibility::AlwaysExpanded)
        .with_synthesize_scrollbar(state.synthesize_scrollbar);
        view.register_scroll_area(area);

        if !state.synthesize_scrollbar {
            // 模拟宿主自绘自定义滚动条热区（节点键并非标准 v_thumb/v_track）。
            view.collector().push_hit(unbound_input::HitRegion::new(
                REG_CUSTOM_BAR_KEY,
                unbound_input::hit::UI_LAYER,
                50,
                Rect::new(304.0, 8.0, 12.0, 184.0),
            ));
        }

        if state.overlay_open {
            // 模拟模态浮层覆盖整个滚动视口与滚动条区域。
            view.collector().push_hit(unbound_input::HitRegion::new(
                REG_PORTAL_KEY,
                unbound_input::HitLayer::TransientPopup,
                900,
                viewport,
            ));
        }
    }
}

#[test]
fn non_synthesized_scroll_area_does_not_hijack_custom_scrollbar_clicks() {
    let mut rt = AppRuntime::new(ScrollbarRegressionApp, Vec2::new(400.0, 300.0));
    rt.state_mut().synthesize_scrollbar = false;
    rt.invalidate();
    rt.frame(0.0);

    let custom_pt = Vec2::new(310.0, 24.0);
    rt.pointer_move(custom_pt);
    rt.pointer_down(custom_pt, PointerButton::Left);
    assert!(
        !rt.is_any_scrollbar_dragging(),
        "non-synthesized ScrollableArea must not hijack custom-node scrollbar press"
    );
    assert_eq!(
        rt.state().pointer_down_targets,
        vec![Some(REG_CUSTOM_BAR_KEY)],
        "custom scrollbar press must reach Application::reduce"
    );
}

#[test]
fn portal_overlay_blocks_underlying_scrollbar_drag_and_track_jump() {
    let mut rt = AppRuntime::new(ScrollbarRegressionApp, Vec2::new(400.0, 300.0));
    rt.state_mut().overlay_open = true;
    rt.invalidate();
    rt.frame(0.0);

    let track = rt
        .scrollbar_track_rect(REG_SCROLL_KEY, ScrollbarAxis::Vertical)
        .expect("overflowing ScrollableArea must expose track rect");
    let thumb = rt
        .scrollbar_thumb_rect(REG_SCROLL_KEY, ScrollbarAxis::Vertical)
        .expect("overflowing ScrollableArea must expose thumb rect");

    // 1. 左键按在浮层覆盖的滑块坐标上，不得启动底层滚动条拖拽。
    rt.pointer_move(thumb.center());
    rt.pointer_down(thumb.center(), PointerButton::Left);
    assert!(
        !rt.is_any_scrollbar_dragging(),
        "portal overlay must block underlying scrollbar thumb drag"
    );
    assert_eq!(
        rt.state().pointer_down_targets.last().copied(),
        Some(Some(REG_PORTAL_KEY)),
        "click must go to the portal overlay instead of underlying scrollbar"
    );
    rt.pointer_up(thumb.center(), PointerButton::Left);

    // 2. 中键点击轨道下方也不得穿透跳转底层滚动条。
    let below = Vec2::new(track.center().x, track.max().y - 10.0);
    rt.pointer_down(below, PointerButton::Middle);
    rt.pointer_up(below, PointerButton::Middle);
    assert_eq!(
        rt.context().scroll_offset(REG_SCROLL_KEY).y,
        0.0,
        "portal overlay must block middle-click track jump on underlying scrollbar"
    );
}

#[test]
fn scrollbar_drag_ignores_secondary_button_up_and_suppresses_spurious_drag_end_and_click() {
    let mut rt = AppRuntime::new(ScrollbarRegressionApp, Vec2::new(400.0, 300.0));
    rt.frame(0.0);

    let track = rt
        .scrollbar_track_rect(REG_SCROLL_KEY, ScrollbarAxis::Vertical)
        .expect("track rect");
    let thumb = rt
        .scrollbar_thumb_rect(REG_SCROLL_KEY, ScrollbarAxis::Vertical)
        .expect("thumb rect");

    // 1. 左键拖拽滑块，中途按/松右键不得中止左键拖拽。
    rt.pointer_move(thumb.center());
    rt.pointer_down(thumb.center(), PointerButton::Left);
    assert!(rt.is_any_scrollbar_dragging());

    let mid = Vec2::new(thumb.center().x, thumb.center().y + 40.0);
    rt.pointer_move(mid);
    let offset_mid = rt.context().scroll_offset(REG_SCROLL_KEY).y;
    assert!(offset_mid > 50.0);

    rt.pointer_down(mid, PointerButton::Right);
    rt.pointer_up(mid, PointerButton::Right);
    assert!(
        rt.is_any_scrollbar_dragging(),
        "releasing Right button must not abort active Left-button scrollbar drag"
    );

    let lower = Vec2::new(thumb.center().x, thumb.center().y + 90.0);
    rt.pointer_move(lower);
    assert!(
        rt.context().scroll_offset(REG_SCROLL_KEY).y > offset_mid,
        "scrollbar drag must continue advancing after secondary button release"
    );

    // 2. 释放左键后不泄漏孤儿 DragEnd 或 Click。
    rt.pointer_up(lower, PointerButton::Left);
    assert!(!rt.is_any_scrollbar_dragging());
    assert_eq!(
        rt.state().drag_end_count,
        0,
        "scrollbar drag release must not leak AppEvent::DragEnd"
    );
    assert!(
        rt.state().click_targets.is_empty(),
        "scrollbar drag release must not leak AppEvent::Click"
    );

    // 3. 点击空白轨道翻页并释放，也不得泄漏孤儿 AppEvent::Click。
    rt.frame(0.0);
    let above_thumb = Vec2::new(track.center().x, track.origin.y + 4.0);
    rt.pointer_move(above_thumb);
    rt.pointer_down(above_thumb, PointerButton::Left);
    rt.pointer_up(above_thumb, PointerButton::Left);
    assert!(
        rt.state().click_targets.is_empty(),
        "scrollbar track click must not leak AppEvent::Click to underlying nodes"
    );
}

#[test]
fn prerotated_bc7_portrait_asset_renders_upright_in_image_widget_and_draw_list() {
    use unbound_app::CompressedTexturePayload;
    use unbound_asset::AssetId;
    use unbound_widgets::image::{ImageDesc, ObjectFit};

    const IMG_KEY: u64 = 0x6110_0001;
    const LIST_KEY: u64 = 0x6110_0002;

    struct Bc7PortraitApp;

    #[derive(Default)]
    struct Bc7PortraitState {
        asset: Option<AssetId>,
    }

    impl Application for Bc7PortraitApp {
        type State = Bc7PortraitState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            Bc7PortraitState::default()
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
            if let Some(asset) = state.asset {
                let card = RawNodeDesc::container()
                    .absolute()
                    .bounds(10.0, 10.0, 120.0, 240.0);
                view.container(IMG_KEY ^ 1, card, |box_view| {
                    box_view.image(
                        IMG_KEY,
                        ImageDesc::new(
                            Rect::new(0.0, 0.0, 120.0, 240.0),
                            Vec2::new(128.0, 256.0),
                            0,
                        )
                        .with_asset(asset)
                        .with_fit(ObjectFit::Contain),
                    );
                });
                let list_box = RawNodeDesc::container()
                    .absolute()
                    .bounds(160.0, 10.0, 80.0, 160.0);
                view.canvas_draw_list_with_layout(
                    LIST_KEY,
                    list_box,
                    Some(Vec2::new(80.0, 160.0)),
                    vec![Draw2dCommand::asset_image(
                        Rect::new(0.0, 0.0, 80.0, 160.0),
                        u64::from(asset.0),
                        [0.0, 0.0, 1.0, 1.0],
                        0.0,
                        1.0,
                    )],
                );
            }
        }
    }

    let mut rt = AppRuntime::new(Bc7PortraitApp, Vec2::new(400.0, 320.0));
    // 构造 128x256 竖图顺时针预旋转为 256x128 存储的 BC7 载荷
    let payload = CompressedTexturePayload::bc7_unorm(256, 128, vec![0u8; 256 * 128])
        .expect("valid bc7 payload")
        .with_pre_rotated_cw90(true)
        .with_logical_size(128, 256);
    let asset = rt
        .asset_hub_mut()
        .submit_compressed_bc7(payload)
        .expect("submit bc7");
    rt.state_mut().asset = Some(asset);
    rt.invalidate();
    rt.frame(1.0 / 60.0);
    rt.invalidate();
    rt.frame(1.0 / 60.0);

    let scene = rt.scene();
    let img_prims: Vec<_> = scene
        .primitives
        .iter()
        .filter(|p| p.prim_type() == PrimType::Image)
        .collect();
    assert_eq!(
        img_prims.len(),
        2,
        "expected both ImageDesc and Draw2dCommand::AssetImage primitives"
    );

    // 1. ImageDesc 必须按竖向逻辑尺寸 (128x256) 贴合 120x240 竖框，严禁压成横条，并置位 CCW90 标志
    let widget_prim = img_prims
        .iter()
        .find(|p| (p.local_pos[0] - 10.0).abs() < 1.0)
        .expect("widget image primitive");
    assert!(
        widget_prim.size[0] < widget_prim.size[1],
        "portrait BC7 primitive must stay upright (w < h), got {:?}",
        widget_prim.size
    );
    assert!(
        (widget_prim.size[0] - 120.0).abs() < 1.0 && (widget_prim.size[1] - 240.0).abs() < 1.0,
        "portrait BC7 must fill 120x240 container without letterboxing, got {:?}",
        widget_prim.size
    );
    let widget_payload = scene.payloads[widget_prim.extra_payload_idx as usize];
    assert!(
        widget_payload.image_rotate_ccw90(),
        "portrait BC7 ImageDesc payload must carry IMAGE_FLAG_ROTATE_CCW90"
    );

    // 2. Draw2dCommand::AssetImage 同样必须继承 IMAGE_FLAG_ROTATE_CCW90 标志
    let draw_list_prim = img_prims
        .iter()
        .find(|p| (p.local_pos[0] - 160.0).abs() < 1.0)
        .expect("draw_list asset_image primitive");
    let draw_list_payload = scene.payloads[draw_list_prim.extra_payload_idx as usize];
    assert!(
        draw_list_payload.image_rotate_ccw90(),
        "portrait BC7 Draw2dCommand::AssetImage payload must carry IMAGE_FLAG_ROTATE_CCW90"
    );
}
