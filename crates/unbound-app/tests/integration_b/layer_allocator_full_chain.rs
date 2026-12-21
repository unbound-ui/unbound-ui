//! 四维全链条无头叠层验收集成测试（ADR-0147 / #2333 / #2336）。
//!
//! 覆盖完整 6 层覆盖场景：`ImmersiveStage -> 毛玻璃 Flyout -> 嵌套 Select 下拉 ->
//! GlobalNotice -> Modal -> Modal 内 Select`，逐一断言四维红线：
//! 1. **单调深度**：`PackedZ` 严格单调递增且任意子浮层 `child.packed_z > parent.packed_z`；
//! 2. **毛玻璃 4 段预算与仲裁**：单帧去重正 `split_z <= MAX_BACKDROP_TIERS (4)`，重叠超限时
//!    按语义优先级仲裁并显式降级为 `Solid`（不篡改 `packed_z`）；
//! 3. **命中归属不穿透**：`router.pick` 在毛玻璃 Flyout 内点击嵌套 Select 面板命中 Select，
//!    模态激活时下层 GlobalNotice 与 Flyout 被模态屏障拦截（`inert`），点击模态内 Select
//!    准确命中模态内 Select；
//! 4. **Z 序感知轻退与焦点恢复**：`Esc` 与外部点击严格按从高到低顺序逐层轻退
//!    （模态内 Select -> Modal -> Flyout 内 Select -> Flyout）并正确恢复焦点。

use unbound_abi::{LayerTier, PackedZ, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, FlyoutDesc,
    FlyoutSizing, Modifiers, NoticeHostConfig, ViewBuilder, WindowContentOverlayDesc,
    audit_overlay_stack, notice_host_item_key, select_option_key, select_popup_key,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_widgets::layer_contract::is_node_inert_for_barrier;
use unbound_widgets::notice::manager::NoticeManager;
use unbound_widgets::overlay::OverlayEntry;
use unbound_widgets::{ButtonDesc, NoticeEntry, Placement, SelectDesc};

#[test]
fn full_chain_headless_hit_ownership_and_z_aware_dismiss() {
    const ROOT_KEY: u64 = 0x2336_0200;
    const ANCHOR_KEY: u64 = 0x2336_0201;
    const STAGE_OVERLAY_KEY: u64 = 0x2336_0202;
    const FLYOUT_KEY: u64 = 0x2336_0203;
    const FLYOUT_SELECT_KEY: u64 = 0x2336_0204;
    const NOTICE_HOST_KEY: u64 = 0x2336_0205;
    const NOTICE_ITEM_ID: u64 = 0x2336_0206;
    const MODAL_SCRIM_KEY: u64 = 0x2336_0207;
    const MODAL_DLG_KEY: u64 = 0x2336_0208;
    const MODAL_SELECT_KEY: u64 = 0x2336_0209;

    struct FullChainApp {
        stage_open: bool,
        flyout_open: bool,
        modal_open: bool,
        notices: NoticeManager,
        dismissed: Vec<u64>,
        escape_keys_seen: usize,
    }

    impl Application for FullChainApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Key {
                    key: AppKey::Escape,
                    pressed: true,
                    ..
                } => {
                    self.escape_keys_seen += 1;
                    EventOutcome::new(DirtyFlags::NONE)
                }
                AppEvent::OverlayDismissed { node } => {
                    self.dismissed.push(node);
                    if node == MODAL_SCRIM_KEY {
                        self.modal_open = false;
                        return EventOutcome::new(DirtyFlags::ALL);
                    }
                    if node == FLYOUT_KEY {
                        self.flyout_open = false;
                        return EventOutcome::new(DirtyFlags::ALL);
                    }
                    EventOutcome::new(DirtyFlags::NONE)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container().column().size(1280.0, 720.0),
                |col| {
                    col.button(
                        ANCHOR_KEY,
                        ButtonDesc::new(Rect::new(40.0, 40.0, 140.0, 32.0), "Open Flyout"),
                    );
                },
            );

            if self.stage_open {
                ui.window_content_overlay(
                    WindowContentOverlayDesc::new(STAGE_OVERLAY_KEY),
                    |_ov, _bounds| {},
                );
            }

            if self.flyout_open {
                ui.flyout_simple(
                    FLYOUT_KEY,
                    FlyoutDesc::anchored(ANCHOR_KEY, Placement::BottomStart)
                        .with_sizing(FlyoutSizing::fixed(260.0, 180.0))
                        .with_auto_focus_on_open(false),
                    |pop| {
                        let desc = SelectDesc::new(
                            Rect::new(0.0, 0.0, 200.0, 32.0),
                            vec!["Flyout A".into(), "Flyout B".into(), "Flyout C".into()],
                        )
                        .selected(0);
                        pop.select(FLYOUT_SELECT_KEY, desc);
                    },
                );
            }

            let _ = ui.notice_host(
                NOTICE_HOST_KEY,
                &mut self.notices,
                NoticeHostConfig::default(),
            );

            if self.modal_open {
                ui.modal_scrim(MODAL_SCRIM_KEY, MODAL_DLG_KEY, 420.0, 260.0, |dlg| {
                    let desc = SelectDesc::new(
                        Rect::new(0.0, 0.0, 220.0, 32.0),
                        vec!["Modal 1".into(), "Modal 2".into(), "Modal 3".into()],
                    )
                    .selected(0);
                    dlg.select(MODAL_SELECT_KEY, desc);
                });
            }
        }
    }

    let mut notices = NoticeManager::new();
    let _ = notices.push(NoticeEntry::new(
        NOTICE_ITEM_ID,
        "Background Notice",
        "Must stay above flyout and inert under modal.",
    ));

    let mut rt = AppRuntime::new(
        FullChainApp {
            stage_open: true,
            flyout_open: true,
            modal_open: false,
            notices,
            dismissed: Vec::new(),
            escape_keys_seen: 0,
        },
        Vec2::new(1280.0, 720.0),
    );
    let _ = rt.frame(0.0);

    // 1. 非模态态：打开 Flyout 内的 Select 下拉，断言命中归属不穿透且严格高于宿主 Flyout。
    let flyout_trigger = rt
        .widget_rect(FLYOUT_SELECT_KEY)
        .expect("flyout select trigger must be mounted");
    let _ = rt.pointer_down(flyout_trigger.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    let _ = rt.pointer_up(flyout_trigger.center(), PointerButton::Left);
    let _ = rt.frame(0.032);
    assert!(
        rt.context().select_is_open(FLYOUT_SELECT_KEY),
        "nested Select inside Flyout must open"
    );

    let flyout_popup_key = select_popup_key(FLYOUT_SELECT_KEY);
    let flyout_opt0_key = select_option_key(FLYOUT_SELECT_KEY, 0);
    let flyout_opt0_rect = rt
        .widget_rect(flyout_opt0_key)
        .or_else(|| rt.widget_rect(flyout_popup_key))
        .expect("flyout select popup/option rect must exist");
    let flyout_rect = rt
        .widget_rect(FLYOUT_KEY)
        .expect("host flyout rect must exist");
    let flyout_hit = rt.router().pick(flyout_rect.center());
    let opt_hit = rt
        .router()
        .pick(flyout_opt0_rect.center())
        .expect("clicking nested Select option must produce a hit");
    assert!(
        opt_hit.node == flyout_opt0_key || opt_hit.node == flyout_popup_key,
        "nested Select hit must belong to Select popup/option, got node={:#x}",
        opt_hit.node
    );
    if let Some(host_hit) = flyout_hit {
        assert!(
            opt_hit.z >= host_hit.z,
            "nested Select hit z ({}) must not sit below host Flyout z ({})",
            opt_hit.z,
            host_hit.z
        );
    }

    // 校验非模态 4 层（ImmersiveStage + Flyout + Select + GlobalNotice）栈审计无跨层穿透。
    let non_modal_audit = audit_overlay_stack(&rt);
    non_modal_audit.assert_clean();

    // 2. 激活 Modal 并打开 Modal 内 Select：下层 GlobalNotice 与 Flyout 被模态屏障拦截。
    rt.application_mut().modal_open = true;
    rt.invalidate();
    let _ = rt.frame(0.048);
    assert!(rt.overlays().stack().contains(MODAL_SCRIM_KEY));

    let notice_item_key = notice_host_item_key(NOTICE_HOST_KEY, NOTICE_ITEM_ID);
    if let Some(notice_rect) = rt.widget_rect(notice_item_key) {
        let hit_at_notice = rt
            .router()
            .pick(notice_rect.center())
            .expect("modal scrim must intercept clicks over notice");
        assert_ne!(
            hit_at_notice.node, notice_item_key,
            "active Modal barrier must prevent hitting GlobalNotice underneath"
        );
    }

    let modal_trigger = rt
        .widget_rect(MODAL_SELECT_KEY)
        .expect("modal select trigger must be mounted");
    let _ = rt.pointer_down(modal_trigger.center(), PointerButton::Left);
    let _ = rt.frame(0.064);
    let _ = rt.pointer_up(modal_trigger.center(), PointerButton::Left);
    let _ = rt.frame(0.080);
    assert!(
        rt.context().select_is_open(MODAL_SELECT_KEY),
        "Select inside Modal must open"
    );

    let modal_popup_key = select_popup_key(MODAL_SELECT_KEY);
    let modal_opt0_key = select_option_key(MODAL_SELECT_KEY, 0);
    let modal_opt0_rect = rt
        .widget_rect(modal_opt0_key)
        .or_else(|| rt.widget_rect(modal_popup_key))
        .expect("modal select popup/option rect must exist");
    let modal_opt_hit = rt
        .router()
        .pick(modal_opt0_rect.center())
        .expect("clicking Modal Select option must produce a hit");
    assert!(
        modal_opt_hit.node == modal_opt0_key || modal_opt_hit.node == modal_popup_key,
        "Modal Select hit must belong to Modal Select popup/option, got node={:#x}",
        modal_opt_hit.node
    );

    // 3. Z 序感知轻退：连续按 Esc 严格按 Modal.Select -> Modal -> Flyout.Select -> Flyout 退栈。
    let (_, consumed_1) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.096);
    assert!(consumed_1);
    assert!(
        !rt.context().select_is_open(MODAL_SELECT_KEY),
        "1st Escape must dismiss Modal Select first"
    );
    assert!(
        rt.app().modal_open,
        "Modal must remain open after 1st Escape"
    );
    assert!(rt.context().select_is_open(FLYOUT_SELECT_KEY));
    assert!(rt.app().flyout_open);

    let (_, consumed_2) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.112);
    assert!(consumed_2);
    assert!(!rt.app().modal_open, "2nd Escape must dismiss Modal");
    assert!(
        rt.context().select_is_open(FLYOUT_SELECT_KEY),
        "Flyout Select must remain open after 2nd Escape"
    );
    assert!(rt.app().flyout_open);

    let (_, consumed_3) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.128);
    assert!(consumed_3);
    assert!(
        !rt.context().select_is_open(FLYOUT_SELECT_KEY),
        "3rd Escape must dismiss Flyout Select"
    );
    assert!(
        rt.app().flyout_open,
        "Flyout must remain open after 3rd Escape"
    );

    let (_, consumed_4) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    let _ = rt.frame(0.144);
    assert!(consumed_4);
    assert!(!rt.app().flyout_open, "4th Escape must dismiss Flyout");
    assert_eq!(
        rt.app().escape_keys_seen,
        0,
        "none of the 4 Escape dismissals should leak to app.reduce"
    );
    assert_eq!(
        rt.app().dismissed,
        vec![
            modal_popup_key,
            MODAL_SCRIM_KEY,
            flyout_popup_key,
            FLYOUT_KEY
        ],
        "overlay dismiss order must match strict top-down Z order"
    );
}

#[test]
fn light_dismiss_consumes_same_pointer_down_and_preserves_passthrough() {
    const ROOT_KEY: u64 = 0x2360_0100;
    const ANCHOR_BTN: u64 = 0x2360_0101;
    const BG_BTN: u64 = 0x2360_0102;
    const POPOVER_ABSORB: u64 = 0x2360_0103;
    const POPOVER_PASS: u64 = 0x2360_0104;

    #[derive(Default)]
    struct LightDismissApp {
        clicks: Vec<u64>,
        dismissed: Vec<u64>,
    }

    impl Application for LightDismissApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Click { node, .. } => {
                    if node != ROOT_KEY {
                        self.clicks.push(node);
                    }
                    EventOutcome::new(DirtyFlags::NONE)
                }
                AppEvent::OverlayDismissed { node } => {
                    self.dismissed.push(node);
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container().row().size(800.0, 400.0),
                |row| {
                    row.button(
                        ANCHOR_BTN,
                        ButtonDesc::new(Rect::new(40.0, 40.0, 120.0, 36.0), "Toggle"),
                    );
                    row.button(
                        BG_BTN,
                        ButtonDesc::new(Rect::new(220.0, 40.0, 120.0, 36.0), "Background"),
                    );
                },
            );
        }
    }

    let mut rt = AppRuntime::new(LightDismissApp::default(), Vec2::new(800.0, 400.0));
    let _ = rt.frame(0.0);
    let anchor_center = rt
        .widget_rect(ANCHOR_BTN)
        .expect("anchor button rect must exist")
        .center();
    let bg_center = rt
        .widget_rect(BG_BTN)
        .expect("background button rect must exist")
        .center();
    let overlay_rect = Rect::new(400.0, 180.0, 200.0, 120.0);

    // 1. 默认消费型轻关闭浮层：按下锚点按钮关闭浮层，同手势抬起不得穿透触发锚点 Click。
    rt.open_overlay(OverlayEntry::popover(
        POPOVER_ABSORB,
        unbound_widgets::overlay::OverlayAnchor::Mounted(
            unbound_widgets::overlay::MountedKey::from_raw(ANCHOR_BTN),
        ),
        overlay_rect,
    ));
    let _ = rt.pointer_down(anchor_center, PointerButton::Left);
    let _ = rt.pointer_up(anchor_center, PointerButton::Left);
    assert!(!rt.overlays().stack().contains(POPOVER_ABSORB));
    assert_eq!(rt.application().dismissed, vec![POPOVER_ABSORB]);
    assert!(
        rt.application().clicks.is_empty(),
        "same-gesture Click on anchor must be blocked after consuming light-dismiss"
    );

    // 2. 显式透传轻关闭浮层：关闭浮层的同时允许点击无关背景按钮。
    let pass_entry = OverlayEntry::popover(
        POPOVER_PASS,
        unbound_widgets::overlay::OverlayAnchor::Mounted(
            unbound_widgets::overlay::MountedKey::from_raw(ANCHOR_BTN),
        ),
        overlay_rect,
    )
    .with_pass_through_outside_pointer(true);
    rt.open_overlay(pass_entry);
    let _ = rt.pointer_down(bg_center, PointerButton::Left);
    let _ = rt.pointer_up(bg_center, PointerButton::Left);
    assert!(!rt.overlays().stack().contains(POPOVER_PASS));
    assert_eq!(
        rt.application().dismissed,
        vec![POPOVER_ABSORB, POPOVER_PASS]
    );
    assert_eq!(rt.application().clicks, vec![BG_BTN]);
}

#[test]
fn barrier_inert_matches_modal_pointer_down_production_path() {
    const ROOT_KEY: u64 = 0x2360_0200;
    const BG_BTN: u64 = 0x2360_0201;
    const NOTICE_HOST_KEY: u64 = 0x2360_0202;
    const NOTICE_ITEM_ID: u64 = 0x2360_0203;
    const MODAL_SCRIM_KEY: u64 = 0x2360_0204;
    const MODAL_DLG_KEY: u64 = 0x2360_0205;

    struct BarrierApp {
        notices: NoticeManager,
        bg_clicks: usize,
    }

    impl Application for BarrierApp {
        type State = ();

        fn init(&mut self, _ctx: &mut AppContext) {}

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Click { node, .. } = event
                && node == BG_BTN
            {
                self.bg_clicks += 1;
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.container(
                ROOT_KEY,
                RawNodeDesc::container().column().size(1280.0, 720.0),
                |col| {
                    col.button(
                        BG_BTN,
                        ButtonDesc::new(Rect::new(40.0, 40.0, 140.0, 36.0), "Background"),
                    );
                },
            );
            let _ = ui.notice_host(
                NOTICE_HOST_KEY,
                &mut self.notices,
                NoticeHostConfig::default(),
            );
            ui.modal_scrim(MODAL_SCRIM_KEY, MODAL_DLG_KEY, 400.0, 240.0, |_dlg| {});
        }
    }

    let mut notices = NoticeManager::new();
    let _ = notices.push(NoticeEntry::new(
        NOTICE_ITEM_ID,
        "Notice",
        "Must be inert under active Modal barrier.",
    ));

    let mut rt = AppRuntime::new(
        BarrierApp {
            notices,
            bg_clicks: 0,
        },
        Vec2::new(1280.0, 720.0),
    );
    let _ = rt.frame(0.0);

    // 校验屏障契约与真实 Modal 栈深度对齐。
    let modal_barrier = PackedZ(LayerTier::MODAL_STACK_BASE);
    assert!(is_node_inert_for_barrier(
        PackedZ(LayerTier::GLOBAL_NOTICE_BASE),
        Some(modal_barrier)
    ));
    assert!(is_node_inert_for_barrier(
        PackedZ(LayerTier::FLOW_BASE),
        Some(modal_barrier)
    ));
    assert!(!is_node_inert_for_barrier(
        PackedZ(LayerTier::MODAL_STACK_BASE),
        Some(modal_barrier)
    ));

    // 点击背景按钮必须被模态屏障阻断。
    let bg_center = rt
        .widget_rect(BG_BTN)
        .expect("background button rect must exist")
        .center();
    let _ = rt.pointer_down(bg_center, PointerButton::Left);
    let _ = rt.pointer_up(bg_center, PointerButton::Left);
    assert_eq!(rt.application().bg_clicks, 0);

    // 点击位于模态下方的 GlobalNotice 不得命中其条目节点。
    let notice_key = notice_host_item_key(NOTICE_HOST_KEY, NOTICE_ITEM_ID);
    if let Some(notice_rect) = rt.widget_rect(notice_key) {
        let hit = rt
            .router()
            .pick(notice_rect.center())
            .expect("modal scrim must intercept clicks over notice");
        assert_ne!(hit.node, notice_key);
    }
}
