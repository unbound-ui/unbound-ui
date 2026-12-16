//! 统一浮层滑出动效（`OverlayMotionRuntime` + `PopupSlide`）端到端集成测试。
//!
//! 覆盖：
//! 1. 一级右键菜单默认 `OverlayMotionKind::None` 0ms 瞬显，悬停展开二级子菜单启动 `PopupSlide`；
//! 2. 动效步进严格属于 Tier 1 ZeroLayout（仅标 `DirtyFlags::PAINT`、不触发布局重建），收敛后 `has_active_animations() == false`；
//! 3. 显式配置 `.with_motion(OverlayMotionKind::PopupSlide)` 的一级左键菜单正常播放入场滑出；
//! 4. `Flyout` 严格仅在 `OverlayMotionKind::PopupSlide` 时接入滑出，`None`/`Fade` 与 `reduced_motion` 均零动画；
//! 5. `Select` 下拉弹层接入滑出并在关闭时 0ms 瞬切清理。

use unbound_anim::MotionPolicy;
use unbound_app::prelude::*;
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, FlyoutDesc,
    Modifiers,
};
use unbound_input::PointerButton;
use unbound_math::Vec2;
use unbound_widgets::{ButtonDesc, MenuItem, OverlayMotionKind, Placement, SelectDesc};

const ANCHOR_KEY: u64 = 0xE001;
const MENU_KEY: u64 = 0xE010;
const FLYOUT_KEY: u64 = 0xE020;
const SELECT_KEY: u64 = 0xE030;

struct ContextMenuMotionApp {
    service: ContextMenuService,
    root_motion: OverlayMotionKind,
}

impl ContextMenuMotionApp {
    fn new(root_motion: OverlayMotionKind) -> Self {
        let mut service = ContextMenuService::new();
        let items = vec![
            MenuItem::action("More")
                .with_submenu(vec![MenuItem::action("Sub A"), MenuItem::action("Sub B")]),
            MenuItem::action("Copy"),
        ];
        let _ = service.open(Vec2::new(40.0, 40.0), ANCHOR_KEY, None, items);
        Self {
            service,
            root_motion,
        }
    }
}

impl Application for ContextMenuMotionApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        view.button(ANCHOR_KEY, ButtonDesc::label("Anchor"));
        let viewport = view.viewport_rect();
        if let Some(desc) = self.service.current_desc(180.0, 260.0, viewport) {
            let desc = desc.with_motion(self.root_motion);
            view.context_menu(MENU_KEY, desc, self.service.state());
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
}

#[test]
fn context_menu_root_is_instant_and_submenu_slides_with_paint_only_tier1() {
    let mut rt = AppRuntime::new(
        ContextMenuMotionApp::new(OverlayMotionKind::None),
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);

    // 默认一级右键菜单 0ms 瞬显：不激活任何浮层滑出动画。
    assert!(!rt.has_active_overlay_motions());

    // 悬停一级菜单第一行（子菜单触发项）-> 立即展开二级子菜单并触发 PopupSlide。
    let _ = rt.pointer_move(Vec2::new(100.0, 58.0));
    let _ = rt.frame(0.0);
    assert!(rt.has_active_overlay_motions());
    assert!(rt.has_active_animations());

    // 中帧步进：仅标记 PAINT（严禁标记 LAYOUT），保持 Tier 1 ZeroLayout。
    let dirty_mid = rt.tick(0.05);
    assert!(dirty_mid.contains(DirtyFlags::PAINT));
    assert!(!dirty_mid.contains(DirtyFlags::LAYOUT));
    let _ = rt.frame(0.0);
    assert!(rt.has_active_overlay_motions());

    // 收敛帧（累计 170ms > 150ms）：停表且不再有活跃浮层滑出动画。
    let dirty_end = rt.tick(0.12);
    assert!(dirty_end.contains(DirtyFlags::PAINT));
    assert!(!dirty_end.contains(DirtyFlags::LAYOUT));
    let _ = rt.frame(0.0);
    assert!(!rt.has_active_overlay_motions());

    // 静止后继续 tick 返回 DirtyFlags::NONE，彻底零空转。
    assert_eq!(rt.tick(0.016), DirtyFlags::NONE);
}

#[test]
fn context_menu_root_with_explicit_popup_slide_animates_and_converges() {
    let mut rt = AppRuntime::new(
        ContextMenuMotionApp::new(OverlayMotionKind::PopupSlide),
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);
    assert!(rt.has_active_overlay_motions());

    let dirty = rt.tick(0.16);
    assert!(dirty.contains(DirtyFlags::PAINT));
    assert!(!dirty.contains(DirtyFlags::LAYOUT));
    let _ = rt.frame(0.0);
    assert!(!rt.has_active_overlay_motions());
}

struct FlyoutMotionApp {
    open: bool,
    motion: OverlayMotionKind,
}

impl Application for FlyoutMotionApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        view.button(ANCHOR_KEY, ButtonDesc::label("Trigger"));
        if self.open {
            let desc =
                FlyoutDesc::anchored(ANCHOR_KEY, Placement::BottomStart).with_motion(self.motion);
            view.flyout_simple(FLYOUT_KEY, desc, |body| {
                body.text_primary(0xE110, "Flyout Item", 13.0, 400);
            });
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
}

#[test]
fn flyout_only_slides_when_popup_slide_and_respects_reduced_motion() {
    let mut rt = AppRuntime::new(
        FlyoutMotionApp {
            open: true,
            motion: OverlayMotionKind::PopupSlide,
        },
        Vec2::new(800.0, 600.0),
    );
    let _ = rt.frame(0.0);
    assert!(rt.has_active_overlay_motions());

    let dirty_mid = rt.tick(0.06);
    assert!(dirty_mid.contains(DirtyFlags::PAINT));
    assert!(!dirty_mid.contains(DirtyFlags::LAYOUT));
    let _ = rt.frame(0.0);
    assert!(rt.has_active_overlay_motions());

    let _ = rt.tick(0.12);
    let _ = rt.frame(0.0);
    assert!(!rt.has_active_overlay_motions());

    // `None` 与 `Fade` 绝不激活滑出动画。
    for exempt in [OverlayMotionKind::None, OverlayMotionKind::Fade] {
        let mut rt_exempt = AppRuntime::new(
            FlyoutMotionApp {
                open: true,
                motion: exempt,
            },
            Vec2::new(800.0, 600.0),
        );
        let _ = rt_exempt.frame(0.0);
        assert!(!rt_exempt.has_active_overlay_motions());
    }

    // `reduced_motion` 策略下首帧瞬切到位，无活跃动画。
    let mut rt_reduced = AppRuntime::new(
        FlyoutMotionApp {
            open: true,
            motion: OverlayMotionKind::PopupSlide,
        },
        Vec2::new(800.0, 600.0),
    );
    rt_reduced.set_motion_policy(MotionPolicy::reduced());
    let _ = rt_reduced.frame(0.0);
    assert!(!rt_reduced.has_active_overlay_motions());
}

struct SelectMotionApp;

impl Application for SelectMotionApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) {}

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        let desc = SelectDesc::options(["Alpha", "Beta", "Gamma"]);
        view.select(SELECT_KEY, desc);
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }
}

#[test]
fn select_popup_slides_on_open_and_clears_instantly_on_close() {
    let mut rt = AppRuntime::new(SelectMotionApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);
    assert!(!rt.has_active_overlay_motions());

    // 点击 Select 触发器展开下拉弹层。
    let rect = rt.widget_rect(SELECT_KEY).expect("select rect");
    let center = rect.center();
    let _ = rt.pointer_down(center, PointerButton::Left);
    let _ = rt.pointer_up(center, PointerButton::Left);
    let _ = rt.frame(0.0);
    assert!(rt.has_active_overlay_motions());

    // 中帧步进仅标 PAINT。
    let dirty_mid = rt.tick(0.05);
    assert!(dirty_mid.contains(DirtyFlags::PAINT));
    assert!(!dirty_mid.contains(DirtyFlags::LAYOUT));
    let _ = rt.frame(0.0);
    assert!(rt.has_active_overlay_motions());

    // 按 Escape 关闭下拉弹层 -> 帧尾立即清理旧键，0ms 瞬切且停表。
    let _ = rt.key(AppKey::Escape, true, Modifiers::default());
    let _ = rt.frame(0.0);
    assert!(!rt.has_active_overlay_motions());
}
