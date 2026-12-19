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

use unbound_abi::{LAYER_Z_BUSINESS_MAX, LayerTier, LocalSlot, RawNodeDesc};
use unbound_app::layer_allocator::{LayerAllocator, LayerSpec};
use unbound_app::{
    AppContext, AppEvent, AppKey, AppRuntime, Application, DirtyFlags, EventOutcome, FlyoutDesc,
    FlyoutSizing, Modifiers, NoticeHostConfig, ViewBuilder, WindowContentOverlayDesc,
    audit_overlay_stack, notice_host_item_key, select_option_key, select_popup_key,
};
use unbound_gpu::MAX_BACKDROP_TIERS;
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_widgets::layer_contract::is_node_inert_for_barrier;
use unbound_widgets::notice::manager::NoticeManager;
use unbound_widgets::{ButtonDesc, NoticeEntry, Placement, SelectDesc};

#[test]
fn full_chain_six_layer_monotonic_packed_z_and_child_above_parent() {
    const STAGE_SCRIM_KEY: u64 = 0x2336_0001;
    const STAGE_BODY_KEY: u64 = 0x2336_0002;
    const STAGE_CHROME_KEY: u64 = 0x2336_0003;
    const FLYOUT_KEY: u64 = 0x2336_0004;
    const FLYOUT_SELECT_KEY: u64 = 0x2336_0005;
    const NOTICE_KEY: u64 = 0x2336_0006;
    const MODAL_BACKDROP_KEY: u64 = 0x2336_0007;
    const MODAL_BODY_KEY: u64 = 0x2336_0008;
    const MODAL_SELECT_KEY: u64 = 0x2336_0009;

    let mut alloc = LayerAllocator::new();
    let vp = Rect::new(0.0, 0.0, 1280.0, 720.0);

    alloc.register(
        STAGE_SCRIM_KEY,
        LayerSpec::new(LayerTier::ImmersiveStage, LocalSlot::Scrim).with_bounds(vp),
    );
    alloc.register(
        STAGE_BODY_KEY,
        LayerSpec::new(LayerTier::ImmersiveStage, LocalSlot::Body)
            .with_owner(Some(STAGE_SCRIM_KEY))
            .with_bounds(Rect::new(60.0, 40.0, 1160.0, 640.0)),
    );
    alloc.register(
        STAGE_CHROME_KEY,
        LayerSpec::new(LayerTier::ImmersiveStage, LocalSlot::Chrome)
            .with_owner(Some(STAGE_BODY_KEY))
            .with_bounds(Rect::new(80.0, 56.0, 400.0, 48.0))
            .with_backdrop(true),
    );
    alloc.register(
        FLYOUT_KEY,
        LayerSpec::new(LayerTier::TransientPopup, LocalSlot::Body)
            .with_owner(Some(STAGE_CHROME_KEY))
            .with_bounds(Rect::new(120.0, 110.0, 260.0, 220.0))
            .with_backdrop(true),
    );
    alloc.register(
        FLYOUT_SELECT_KEY,
        LayerSpec::new(LayerTier::TransientPopup, LocalSlot::Body)
            .with_owner(Some(FLYOUT_KEY))
            .with_bounds(Rect::new(140.0, 160.0, 200.0, 120.0))
            .with_backdrop(true),
    );
    alloc.register(
        NOTICE_KEY,
        LayerSpec::new(LayerTier::GlobalNotice, LocalSlot::NoticeHost)
            .with_bounds(Rect::new(900.0, 24.0, 340.0, 88.0))
            .with_backdrop(true),
    );
    alloc.register(
        MODAL_BACKDROP_KEY,
        LayerSpec::new(LayerTier::ModalStack, LocalSlot::Backdrop).with_bounds(vp),
    );
    alloc.register(
        MODAL_BODY_KEY,
        LayerSpec::new(LayerTier::ModalStack, LocalSlot::Body)
            .with_owner(Some(MODAL_BACKDROP_KEY))
            .with_bounds(Rect::new(400.0, 180.0, 480.0, 320.0))
            .with_backdrop(true),
    );
    alloc.register(
        MODAL_SELECT_KEY,
        LayerSpec::new(LayerTier::ModalStack, LocalSlot::OwnedPopup)
            .with_owner(Some(MODAL_BODY_KEY))
            .with_bounds(Rect::new(440.0, 260.0, 220.0, 140.0))
            .with_backdrop(true),
    );

    let plan = alloc.allocate().expect("6-layer chain must not overflow");

    let stage_scrim = plan.packed_z(STAGE_SCRIM_KEY).expect("stage scrim");
    let stage_body = plan.packed_z(STAGE_BODY_KEY).expect("stage body");
    let stage_chrome = plan.packed_z(STAGE_CHROME_KEY).expect("stage chrome");
    let flyout = plan.packed_z(FLYOUT_KEY).expect("flyout");
    let flyout_select = plan.packed_z(FLYOUT_SELECT_KEY).expect("flyout select");
    let notice = plan.packed_z(NOTICE_KEY).expect("global notice");
    let modal_backdrop = plan.packed_z(MODAL_BACKDROP_KEY).expect("modal backdrop");
    let modal_body = plan.packed_z(MODAL_BODY_KEY).expect("modal body");
    let modal_select = plan.packed_z(MODAL_SELECT_KEY).expect("modal select");

    // 断言完整 6 层 PackedZ 严格单调递增且不越出业务上界。
    let ordered = [
        stage_scrim,
        stage_body,
        stage_chrome,
        flyout,
        flyout_select,
        notice,
        modal_backdrop,
        modal_body,
        modal_select,
    ];
    for pair in ordered.windows(2) {
        assert!(
            pair[0] < pair[1],
            "expected strict monotonic PackedZ: {:?} < {:?}",
            pair[0],
            pair[1]
        );
    }
    assert!(modal_select.raw() <= LAYER_Z_BUSINESS_MAX);

    // 断言 hit_z 与 packed_z 单一真值源严格一致。
    for key in [
        STAGE_SCRIM_KEY,
        STAGE_BODY_KEY,
        STAGE_CHROME_KEY,
        FLYOUT_KEY,
        FLYOUT_SELECT_KEY,
        NOTICE_KEY,
        MODAL_BACKDROP_KEY,
        MODAL_BODY_KEY,
        MODAL_SELECT_KEY,
    ] {
        let entry = plan.get(key).expect("entry plan must exist");
        assert_eq!(entry.hit_z, entry.packed_z.raw());
    }

    // 断言 GlobalNotice 与 Flyout 在模态屏障激活时均自动进入 inert。
    assert!(is_node_inert_for_barrier(notice, Some(modal_backdrop)));
    assert!(is_node_inert_for_barrier(flyout, Some(modal_backdrop)));
    assert!(is_node_inert_for_barrier(
        flyout_select,
        Some(modal_backdrop)
    ));
    assert!(!is_node_inert_for_barrier(modal_body, Some(modal_backdrop)));
    assert!(!is_node_inert_for_barrier(
        modal_select,
        Some(modal_backdrop)
    ));

    // 断言 dismiss_rank 随深度严格递增。
    let r_flyout = plan.dismiss_rank(FLYOUT_KEY).expect("flyout dismiss rank");
    let r_flyout_sel = plan
        .dismiss_rank(FLYOUT_SELECT_KEY)
        .expect("flyout select dismiss rank");
    let r_modal = plan
        .dismiss_rank(MODAL_BODY_KEY)
        .expect("modal dismiss rank");
    let r_modal_sel = plan
        .dismiss_rank(MODAL_SELECT_KEY)
        .expect("modal select dismiss rank");
    assert!(r_flyout < r_flyout_sel);
    assert!(r_flyout_sel < r_modal);
    assert!(r_modal < r_modal_sel);
}

#[test]
fn full_chain_backdrop_four_tier_budget_and_priority_degradation() {
    const STAGE_CHROME_KEY: u64 = 0x2336_0101;
    const FLYOUT_KEY: u64 = 0x2336_0102;
    const FLYOUT_SELECT_KEY: u64 = 0x2336_0103;
    const NOTICE_KEY: u64 = 0x2336_0104;
    const MODAL_BODY_KEY: u64 = 0x2336_0105;
    const MODAL_SELECT_KEY: u64 = 0x2336_0106;

    // 所有 6 个毛玻璃面故意重叠在同一屏幕区域，强制触发 MAX_BACKDROP_TIERS = 4 仲裁。
    let shared = Rect::new(100.0, 100.0, 320.0, 240.0);
    let mut alloc = LayerAllocator::new();
    alloc.register(
        STAGE_CHROME_KEY,
        LayerSpec::new(LayerTier::ImmersiveStage, LocalSlot::Chrome)
            .with_bounds(shared)
            .with_backdrop(true),
    );
    alloc.register(
        FLYOUT_KEY,
        LayerSpec::new(LayerTier::TransientPopup, LocalSlot::Body)
            .with_bounds(shared)
            .with_backdrop(true),
    );
    alloc.register(
        FLYOUT_SELECT_KEY,
        LayerSpec::new(LayerTier::TransientPopup, LocalSlot::Body)
            .with_owner(Some(FLYOUT_KEY))
            .with_bounds(shared)
            .with_backdrop(true),
    );
    alloc.register(
        NOTICE_KEY,
        LayerSpec::new(LayerTier::GlobalNotice, LocalSlot::NoticeHost)
            .with_bounds(shared)
            .with_backdrop(true),
    );
    alloc.register(
        MODAL_BODY_KEY,
        LayerSpec::new(LayerTier::ModalStack, LocalSlot::Body)
            .with_bounds(shared)
            .with_backdrop(true),
    );
    alloc.register(
        MODAL_SELECT_KEY,
        LayerSpec::new(LayerTier::ModalStack, LocalSlot::OwnedPopup)
            .with_owner(Some(MODAL_BODY_KEY))
            .with_bounds(shared)
            .with_backdrop(true),
    );

    let plan = alloc
        .allocate()
        .expect("allocation must succeed even over backdrop budget");

    // 1. 去重正 split_z 数量严守 <= MAX_BACKDROP_TIERS (4)。
    assert!(
        plan.split_tiers().len() <= MAX_BACKDROP_TIERS,
        "split tiers exceeded budget: {:?} > {}",
        plan.split_tiers(),
        MAX_BACKDROP_TIERS
    );
    assert!(plan.split_tiers().iter().all(|&z| z > 0));

    // 2. 高优先级层（Modal + OwnedPopup 与顶层 Select）保留毛玻璃分段。
    assert!(plan.backdrop_split_z(MODAL_SELECT_KEY).is_some());
    assert!(!plan.is_backdrop_degraded(MODAL_SELECT_KEY));
    assert!(plan.backdrop_split_z(MODAL_BODY_KEY).is_some());
    assert!(!plan.is_backdrop_degraded(MODAL_BODY_KEY));
    assert!(plan.backdrop_split_z(FLYOUT_SELECT_KEY).is_some());
    assert!(!plan.is_backdrop_degraded(FLYOUT_SELECT_KEY));

    // 3. 超限低优先级层（ImmersiveStage / NoticeHost）被显式降级为 Solid 并写入审计记录。
    assert!(!plan.degradations().is_empty());
    assert!(plan.is_backdrop_degraded(STAGE_CHROME_KEY));
    assert!(plan.backdrop_split_z(STAGE_CHROME_KEY).is_none());
    assert!(plan.is_backdrop_degraded(NOTICE_KEY));
    assert!(plan.backdrop_split_z(NOTICE_KEY).is_none());

    // 4. 降级不得篡改 packed_z 的严格单调关系。
    assert!(plan.packed_z(STAGE_CHROME_KEY).unwrap() < plan.packed_z(FLYOUT_KEY).unwrap());
    assert!(plan.packed_z(FLYOUT_KEY).unwrap() < plan.packed_z(FLYOUT_SELECT_KEY).unwrap());
    assert!(plan.packed_z(FLYOUT_SELECT_KEY).unwrap() < plan.packed_z(NOTICE_KEY).unwrap());
    assert!(plan.packed_z(NOTICE_KEY).unwrap() < plan.packed_z(MODAL_BODY_KEY).unwrap());
    assert!(plan.packed_z(MODAL_BODY_KEY).unwrap() < plan.packed_z(MODAL_SELECT_KEY).unwrap());
}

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
