//! End-to-end Win11 Settings conformance integration tests for `unbound-app`.
//!
//! Guards:
//! 1. Ancestor hover bubbling on clickable `SettingsCard` (drill-in) and `SettingsExpander`
//!    headers when hovering child controls, non-bubbling on static cards, and strict
//!    non-piercing isolation when occluded by an overlay/modal.
//! 2. Exact Phase 1 layout coordinates and `1px` full-bleed dividers produced by
//!    `SettingsPage`, `SettingsSection`, `SettingsCardGroup`, and `SettingsExpanderBody`.
//! 3. `SettingsUpdateHero` zero layout shift between Idle and Checking states, plus
//!    `SettingsListToolbar`, `SettingsListItemCard`, and `SettingsExpandableListItem`
//!    measured geometry alignment.

use unbound_abi::Edges;
use unbound_app::testing::{HeadlessTestHarness, InteractionDriver};
use unbound_app::{
    AppContext, AppEvent, Application, DirtyFlags, EventOutcome, ModalSizePreset,
    SettingsExpandableListItem, SettingsListItemCard, SettingsListToolbar, SettingsUpdateHero,
    StandardModal, ViewBuilder, mix_key,
};
use unbound_icons::FluentIcon;
use unbound_theme::typography::geometry as geo;
use unbound_widgets::{
    ButtonDesc, ButtonSize, ButtonVariant, SettingsIconSlot, SwitchDesc, WidgetIcon,
};

#[test]
fn clickable_card_and_expander_bubble_ancestor_hover_static_does_not_and_overlay_blocks_piercing() {
    const PAGE_KEY: u64 = 0x5100_0001;
    const GROUP_KEY: u64 = 0x5100_0002;
    const DRILL_CARD_KEY: u64 = 0x5100_0010;
    const STATIC_CARD_KEY: u64 = 0x5100_0020;
    const STATIC_BTN_KEY: u64 = 0x5100_0021;
    const EXPANDER_KEY: u64 = 0x5100_0030;
    const EXPANDER_HEADER_BTN_KEY: u64 = 0x5100_0031;
    const OVERLAY_MODAL_KEY: u64 = 0x5100_0090;

    struct HoverConformanceApp;

    impl Application for HoverConformanceApp {
        type State = bool; // whether an occluding overlay is active

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            false
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, overlay_open: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.settings_page(PAGE_KEY, |page| {
                page.card_group(GROUP_KEY, |group| {
                    // 1. Clickable drill-in card (has RECEIVE_ANCESTOR_HOVER).
                    group.drill_in_card(
                        DRILL_CARD_KEY,
                        SettingsIconSlot::fluent(FluentIcon::Settings),
                        "Display",
                        "Monitors, brightness, night light",
                        |_, _| {},
                    );

                    // 2. Static carrying card (must NOT bubble hover to card surface).
                    group.card(
                        STATIC_CARD_KEY,
                        SettingsIconSlot::fluent(FluentIcon::Globe),
                        "Sound",
                        "Volume levels and output devices",
                        |right, _| {
                            right.unscoped(|u| {
                                u.button(
                                    STATIC_BTN_KEY,
                                    ButtonDesc::label("Configure")
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Md),
                                );
                            });
                        },
                    );

                    // 3. Expander card with inline header button (header must stay hovered when
                    //    hovering the header child control).
                    group.expander_with_header_control(
                        EXPANDER_KEY,
                        SettingsIconSlot::fluent(FluentIcon::Palette),
                        "Accent color",
                        "Choose an accent color",
                        false,
                        |header_right| {
                            header_right.unscoped(|u| {
                                u.button(
                                    EXPANDER_HEADER_BTN_KEY,
                                    ButtonDesc::label("Manual")
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Md),
                                );
                            });
                        },
                        |body| {
                            body.row(
                                0x5100_0032u64,
                                "Show accent color on title bars",
                                "",
                                |ctrl, _| {
                                    ctrl.switch(0x5100_0033u64, SwitchDesc::on(true));
                                },
                            );
                        },
                    );
                });
            });

            if *overlay_open {
                // Full-viewport modal scrim in ZBand::Modal that blocks underlying pointer hover.
                let modal = StandardModal::new(OVERLAY_MODAL_KEY, ModalSizePreset::Md)
                    .title("Blocking Modal");
                ui.modal(modal, |_| {});
            }
        }
    }

    let mut harness = HeadlessTestHarness::new(HoverConformanceApp, 1280, 900);
    harness.step_frames(1, 1.0 / 60.0);

    // 1. Hovering the drill-in card directly highlights the drill-in card.
    let drill_rect = harness
        .runtime()
        .widget_rect(DRILL_CARD_KEY)
        .expect("drill-in card rect");
    harness.runtime_mut().pointer_move(drill_rect.center());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(
        harness.runtime().context().is_hovered(DRILL_CARD_KEY),
        "clickable drill-in card must be hovered under pointer"
    );

    // 2. Hovering a child button inside a static card hovers the child button,
    //    NOT the static card container.
    let static_btn_rect = harness
        .runtime()
        .widget_rect(STATIC_BTN_KEY)
        .expect("static card child button rect");
    harness.runtime_mut().pointer_move(static_btn_rect.center());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(
        harness.runtime().context().is_hovered(STATIC_BTN_KEY),
        "child button inside static card must be hovered"
    );
    assert!(
        !harness.runtime().context().is_hovered(STATIC_CARD_KEY),
        "static carrying card must NOT bubble ancestor hover when hovering child control"
    );

    // 3. Hovering a child button inside a SettingsExpander header keeps the expander header
    //    ancestor hovered via RECEIVE_ANCESTOR_HOVER bubbling.
    let exp_btn_rect = harness
        .runtime()
        .widget_rect(EXPANDER_HEADER_BTN_KEY)
        .expect("expander header button rect");
    harness.runtime_mut().pointer_move(exp_btn_rect.center());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(
        harness
            .runtime()
            .context()
            .is_hovered(EXPANDER_HEADER_BTN_KEY),
        "expander header child button must be hovered"
    );
    assert!(
        harness.runtime().context().is_hovered(EXPANDER_KEY),
        "SettingsExpander header must stay hovered via ancestor bubbling when hovering header child control"
    );

    // 4. When a ZBand::Modal overlay covers the viewport, pointer hover must NOT pierce through
    //    to the underlying SettingsExpander header or drill-in card.
    *harness.runtime_mut().state_mut() = true;
    harness.runtime_mut().request_full_rebuild();
    harness.step_frames(1, 1.0 / 60.0);

    harness.runtime_mut().pointer_move(exp_btn_rect.center());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(
        !harness.runtime().context().is_hovered(EXPANDER_KEY)
            && !harness
                .runtime()
                .context()
                .is_hovered(EXPANDER_HEADER_BTN_KEY),
        "occluding modal overlay must prevent hover from piercing to underlying expander header"
    );

    harness.runtime_mut().pointer_move(drill_rect.center());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(
        !harness.runtime().context().is_hovered(DRILL_CARD_KEY),
        "occluding modal overlay must prevent hover from piercing to underlying drill-in card"
    );
}

#[test]
fn semantic_settings_containers_produce_exact_phase1_coordinates_and_dividers() {
    const PAGE_KEY: u64 = 0x5200_0001;
    const SEC1_KEY: u64 = 0x5200_0010;
    const SEC2_KEY: u64 = 0x5200_0020;
    const CARD1_KEY: u64 = 0x5200_0011;
    const CARD2_KEY: u64 = 0x5200_0012;
    const EXP_KEY: u64 = 0x5200_0021;
    const EXP_ROW1_KEY: u64 = 0x5200_0022;
    const EXP_ROW2_KEY: u64 = 0x5200_0023;

    struct LayoutConformanceApp;
    impl Application for LayoutConformanceApp {
        type State = ();
        fn init(&mut self, _: &mut AppContext) -> Self::State {}
        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.settings_page(PAGE_KEY, |page| {
                page.section(SEC1_KEY, "General", |sec| {
                    sec.card(
                        CARD1_KEY,
                        SettingsIconSlot::ExplicitlyIconless,
                        "Startup",
                        "Launch on login",
                        |right, _| {
                            right.button(
                                0x5200_0101u64,
                                ButtonDesc::label("Open").size(ButtonSize::Md),
                            );
                        },
                    );
                    sec.toggle_card(
                        CARD2_KEY,
                        SettingsIconSlot::fluent(FluentIcon::Settings),
                        "Telemetry",
                        "Send diagnostics",
                        |right, _| {
                            right.switch(0x5200_0102u64, SwitchDesc::on(true));
                        },
                    );
                });

                page.section(SEC2_KEY, "Advanced", |sec| {
                    sec.expander(
                        EXP_KEY,
                        SettingsIconSlot::fluent(FluentIcon::Shield),
                        "Security",
                        "Manage protection rules",
                        true,
                        |body| {
                            body.row(EXP_ROW1_KEY, "Firewall", "Active", |right, _| {
                                right.switch(0x5200_0201u64, SwitchDesc::on(true));
                            });
                            body.row(EXP_ROW2_KEY, "Sandbox", "Enabled", |right, _| {
                                right.switch(0x5200_0202u64, SwitchDesc::on(false));
                            });
                        },
                    );
                });
            });
        }
    }

    let mut harness = HeadlessTestHarness::new(LayoutConformanceApp, 1280, 900);
    harness.step_frames(1, 1.0 / 60.0);
    let rt = harness.runtime();

    // 1. Inter-card stack gap = 3px (exact coordinate delta between card 1 bottom and card 2 top).
    let card1_rect = rt.widget_rect(CARD1_KEY).expect("card1 rect");
    let card2_rect = rt.widget_rect(CARD2_KEY).expect("card2 rect");
    assert!(
        (card2_rect.origin.y - card1_rect.max().y - geo::SETTINGS_CARD_STACK_GAP).abs() < 0.5,
        "adjacent cards in same section must be separated by 3px stack gap: card1={card1_rect:?}, card2={card2_rect:?}"
    );
    assert!(card1_rect.size.y >= geo::SETTINGS_CARD_MIN_HEIGHT - 0.5);
    assert!(card2_rect.size.y >= geo::SETTINGS_CARD_TOGGLE_MIN_HEIGHT - 0.5);

    // 2. Inter-section gap = 32px (exact coordinate delta between section 1 bottom and section 2 top).
    let sec1_rect = rt.widget_rect(SEC1_KEY).expect("sec1 rect");
    let sec2_rect = rt.widget_rect(SEC2_KEY).expect("sec2 rect");
    assert!(
        (sec2_rect.origin.y - sec1_rect.max().y - geo::SETTINGS_SECTION_GAP).abs() < 0.5,
        "adjacent sections must be separated by 32px gap: sec1={sec1_rect:?}, sec2={sec2_rect:?}"
    );

    // 3. Section header to first card gap = 8px.
    let sec1_node = rt
        .world()
        .get(rt.world().find_key(SEC1_KEY).unwrap())
        .unwrap();
    assert_eq!(sec1_node.desc.gap_row, geo::SETTINGS_SECTION_HEADER_GAP);

    // 4. Expander child rows have 59px left inset, 45px right inset, >= 50px height,
    //    and a 1px full-bleed divider between row 1 and row 2.
    let row1_rect = rt.widget_rect(EXP_ROW1_KEY).expect("expander row1 rect");
    let row2_rect = rt.widget_rect(EXP_ROW2_KEY).expect("expander row2 rect");
    let divider_key = mix_key(EXP_ROW2_KEY, 0xd171de);
    let divider_rect = rt.widget_rect(divider_key).expect("expander 1px divider");
    assert_eq!(
        divider_rect.size.y,
        geo::SETTINGS_EXPANDER_DIVIDER_THICKNESS
    );
    let has_crisp_settings_divider = rt.host_primitives().iter().any(|prim| {
        prim.prim_type() == unbound_gpu::data::PrimType::Line
            && prim.fill_token_or_uv == u32::from(unbound_theme::Token::SETTINGS_CARD_DIVIDER.raw())
            && (((prim.prim_type_and_flags >> 16) as u16)
                & unbound_gpu::data::PrimFlags::NO_AA.bits())
                != 0
            && (prim.local_pos[1] - divider_rect.origin.y).abs() <= 1.0
    });
    assert!(
        has_crisp_settings_divider,
        "expander child row divider must emit PrimType::Line + PrimFlags::NO_AA + Token::SETTINGS_CARD_DIVIDER"
    );
    assert!(
        (row2_rect.origin.y - row1_rect.max().y - geo::SETTINGS_EXPANDER_DIVIDER_THICKNESS).abs()
            < 0.5,
        "expander child rows must be separated by exact 1px divider"
    );
    let row1_node = rt
        .world()
        .get(rt.world().find_key(EXP_ROW1_KEY).unwrap())
        .unwrap();
    assert_eq!(row1_node.desc.padding.left, geo::SETTINGS_ROW_TEXT_INSET);
    assert_eq!(
        row1_node.desc.padding.right,
        geo::SETTINGS_TRAILING_EXPANDER_INSET
    );
}

#[test]
fn update_hero_zero_layout_shift_and_list_archetype_geometry_match_phase1() {
    const PAGE_KEY: u64 = 0x5300_0001;
    const HERO_KEY: u64 = 0x5300_0010;
    const HERO_BTN_KEY: u64 = 0x5300_0011;
    const TOOLBAR_KEY: u64 = 0x5300_0020;
    const SEARCH_KEY: u64 = 0x5300_0021;
    const LIST_GROUP_KEY: u64 = 0x5300_0030;
    const ITEM1_KEY: u64 = 0x5300_0031;
    const MORE_BTN_KEY: u64 = 0x5300_0032;
    const EXP_ITEM_KEY: u64 = 0x5300_0033;

    struct ArchetypeConformanceApp;
    impl Application for ArchetypeConformanceApp {
        type State = bool; // checking
        fn init(&mut self, _: &mut AppContext) -> Self::State {
            false
        }
        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, checking: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.settings_page(PAGE_KEY, |page| {
                page.update_hero(
                    HERO_KEY,
                    SettingsUpdateHero::new(
                        SettingsIconSlot::status_ok(WidgetIcon::fluent(FluentIcon::Sync)),
                        if *checking {
                            "Checking for updates..."
                        } else {
                            "You're up to date"
                        },
                        "Last checked: Today, 09:00",
                        HERO_BTN_KEY,
                        "Check for updates",
                    )
                    .with_checking(*checking),
                );

                page.list_toolbar(
                    TOOLBAR_KEY,
                    SettingsListToolbar::new(SEARCH_KEY, "Search extensions", "2 extensions"),
                    |_| {},
                    |_| {},
                );

                page.card_group(LIST_GROUP_KEY, |group| {
                    group.list_item_card(
                        ITEM1_KEY,
                        SettingsListItemCard::new(
                            SettingsIconSlot::fluent(FluentIcon::Package),
                            "Core Extension",
                            ["1.2.0", "Built-in", "2026-12-10"],
                        )
                        .with_trailing_summary("4.2 MB")
                        .with_more_button(MORE_BTN_KEY),
                        |_| {},
                    );
                    group.expandable_list_item(
                        EXP_ITEM_KEY,
                        SettingsExpandableListItem::new(
                            SettingsIconSlot::fluent(FluentIcon::Layers),
                            "Protocol Bridge",
                            ["2.0.0", "Active"],
                            false,
                        ),
                        |_| {},
                        |body| {
                            body.row(0x5300_0034u64, "Auto-start", "", |c, _| {
                                c.switch(0x5300_0035u64, SwitchDesc::on(true));
                            });
                        },
                    );
                });
            });
        }
    }

    let mut harness = HeadlessTestHarness::new(ArchetypeConformanceApp, 1280, 900);
    harness.step_frames(1, 1.0 / 60.0);

    // 1. UpdateHero Idle vs Checking zero layout shift.
    let idle_hero_rect = harness.runtime().widget_rect(HERO_KEY).expect("hero rect");
    let idle_btn_rect = harness
        .runtime()
        .widget_rect(HERO_BTN_KEY)
        .expect("hero btn rect");
    let idle_toolbar_rect = harness
        .runtime()
        .widget_rect(TOOLBAR_KEY)
        .expect("toolbar rect");

    assert_eq!(
        idle_btn_rect.size.y,
        geo::SETTINGS_UPDATE_HERO_BUTTON_HEIGHT
    );
    assert!(idle_btn_rect.size.x >= geo::SETTINGS_UPDATE_HERO_BUTTON_WIDTH - 0.5);

    // Idle state primary button is interactive and hoverable.
    harness.runtime_mut().pointer_move(idle_btn_rect.center());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(
        harness.runtime().context().is_hovered(HERO_BTN_KEY),
        "UpdateHero primary button must be hoverable in Idle state"
    );

    *harness.runtime_mut().state_mut() = true;
    harness.runtime_mut().request_full_rebuild();
    harness.step_frames(1, 1.0 / 60.0);

    let checking_hero_rect = harness.runtime().widget_rect(HERO_KEY).expect("hero rect");
    let checking_btn_rect = harness
        .runtime()
        .widget_rect(HERO_BTN_KEY)
        .expect("hero btn rect");
    let checking_toolbar_rect = harness
        .runtime()
        .widget_rect(TOOLBAR_KEY)
        .expect("toolbar rect");
    let checking_prog_rect = harness
        .runtime()
        .widget_rect(mix_key(HERO_KEY, 0x4e20_0007))
        .expect("checking progress bar rect");

    assert_eq!(
        idle_hero_rect.size, checking_hero_rect.size,
        "UpdateHero height must not shift between Idle and Checking states"
    );
    assert_eq!(
        idle_btn_rect, checking_btn_rect,
        "UpdateHero primary button rect must have zero layout shift in Checking state"
    );
    assert_eq!(
        idle_toolbar_rect.origin, checking_toolbar_rect.origin,
        "content below UpdateHero must not shift when entering Checking state"
    );
    assert_eq!(
        checking_prog_rect.size.x,
        geo::SETTINGS_UPDATE_HERO_PROGRESS_WIDTH
    );
    assert_eq!(
        checking_prog_rect.size.y,
        geo::SETTINGS_UPDATE_HERO_PROGRESS_HEIGHT
    );
    assert!(
        (checking_prog_rect.center().y - checking_btn_rect.center().y).abs() < 0.5,
        "Checking progress bar must align vertically with disabled primary button: prog={checking_prog_rect:?}, btn={checking_btn_rect:?}"
    );

    // Checking state primary button is truly disabled (not hoverable / no hit region).
    harness
        .runtime_mut()
        .pointer_move(checking_btn_rect.center());
    harness.step_frames(1, 1.0 / 60.0);
    assert!(
        !harness.runtime().context().is_hovered(HERO_BTN_KEY),
        "UpdateHero primary button must be truly disabled in Checking state"
    );

    // 2. ListToolbar & ListItemCard Phase 1 geometry alignment.
    let rt = harness.runtime();
    let search_rect = rt.widget_rect(SEARCH_KEY).expect("search box rect");
    assert_eq!(search_rect.size.x, geo::SETTINGS_LIST_SEARCH_WIDTH);
    assert_eq!(search_rect.size.y, geo::SETTINGS_LIST_SEARCH_HEIGHT);

    let item1_rect = rt.widget_rect(ITEM1_KEY).expect("list item card rect");
    assert!(item1_rect.size.y >= geo::SETTINGS_CARD_MIN_HEIGHT - 0.5);
    let item1_node = rt
        .world()
        .get(rt.world().find_key(ITEM1_KEY).unwrap())
        .unwrap();
    assert_eq!(
        item1_node.desc.padding,
        Edges::ltrb(
            geo::SETTINGS_ROW_ICON_INSET,
            12.0,
            geo::SETTINGS_TRAILING_INSET,
            12.0
        )
    );
    assert_eq!(item1_node.desc.gap_column, geo::SETTINGS_LIST_ITEM_ICON_GAP);

    let more_rect = rt.widget_rect(MORE_BTN_KEY).expect("more button rect");
    assert_eq!(more_rect.size.x, geo::SETTINGS_LIST_ITEM_MORE_BUTTON_SIZE);
    assert_eq!(more_rect.size.y, geo::SETTINGS_LIST_ITEM_MORE_BUTTON_SIZE);

    let exp_item_rect = rt.widget_rect(EXP_ITEM_KEY).expect("expandable list item");
    assert!(exp_item_rect.size.y >= geo::SETTINGS_EXPANDER_HEADER_HEIGHT - 0.5);
}

#[test]
fn settings_card_embedded_path_picker_zero_layout_shift_and_responsive_hysteresis() {
    use unbound_abi::{Dim, RawNodeDesc};
    use unbound_widgets::{PATH_PICKER_BROWSE_BUTTON_WIDTH, PathPickerDesc};

    const CARD_KEY: u64 = 0x5100_0200;
    const PICKER_KEY: u64 = 0x5100_0201;
    const FOLLOW_ROW_KEY: u64 = 0x5100_0202;
    const FOLLOW_SWITCH_KEY: u64 = 0x5100_0203;

    struct CardPickerState {
        card_width: f32,
        path: String,
    }

    struct CardPickerApp;
    impl Application for CardPickerApp {
        type State = CardPickerState;

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            CardPickerState {
                card_width: 480.0,
                path: r"C:\Packages\release.zip".to_owned(),
            }
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            let wrap = RawNodeDesc::container()
                .column()
                .width(Dim::px(state.card_width));
            ui.container(0x5100_01FF, wrap, |col| {
                col.settings_card(CARD_KEY, |card| {
                    card.custom_row(mix_key(CARD_KEY, 1), |row| {
                        let desc = PathPickerDesc::file(state.path.clone())
                            .with_browse_tooltip("Browse local package")
                            .with_allow_empty(true);
                        row.path_picker_bound::<CardPickerState>(PICKER_KEY, desc, |s, v| {
                            s.path = v.to_owned();
                        });
                    });
                    card.row(
                        FOLLOW_ROW_KEY,
                        "Auto verify",
                        "Check signature",
                        |ctrl, _| {
                            ctrl.switch(FOLLOW_SWITCH_KEY, SwitchDesc::on(true));
                        },
                    );
                });
            });
        }
    }

    let mut harness = HeadlessTestHarness::new(CardPickerApp, 800, 400);
    harness.step_frames(1, 1.0 / 60.0);

    let browse_key = PathPickerDesc::browse_key(PICKER_KEY);
    let follow_rect_valid = harness
        .runtime()
        .widget_rect(FOLLOW_ROW_KEY)
        .expect("follow row rect valid");

    // 宽卡片下为带文案展开态按钮。
    let wide_btn_w = harness
        .runtime()
        .widget_rect(browse_key)
        .expect("browse btn rect wide")
        .size
        .x;
    assert!(
        wide_btn_w > PATH_PICKER_BROWSE_BUTTON_WIDTH + 10.0,
        "expected expanded button inside wide SettingsCard, got {wide_btn_w}"
    );

    // 合法态 -> 非法路径错误态切换：后续设置行坐标与尺寸严格 0x0px 不变。
    harness.runtime_mut().state_mut().path = r"C:\Packages\bad*name.zip".to_owned();
    harness
        .runtime_mut()
        .context_mut()
        .set_path_picker_value(PICKER_KEY, r"C:\Packages\bad*name.zip");
    harness.runtime_mut().request_full_rebuild();
    harness.step_frames(1, 1.0 / 60.0);
    let follow_rect_invalid = harness
        .runtime()
        .widget_rect(FOLLOW_ROW_KEY)
        .expect("follow row rect invalid");
    assert_eq!(
        follow_rect_valid, follow_rect_invalid,
        "SettingsCard PathPicker validation toggle must produce 0x0px layout shift"
    );

    // 卡片缩窄至 340px（扣除内边距后内容宽 < 340px）：同帧收敛为 32px 紧凑图标按钮。
    harness.runtime_mut().state_mut().card_width = 340.0;
    harness.runtime_mut().request_full_rebuild();
    harness.step_frames(1, 1.0 / 60.0);
    let compact_btn_w = harness
        .runtime()
        .widget_rect(browse_key)
        .expect("browse btn rect compact")
        .size
        .x;
    assert!(
        (compact_btn_w - PATH_PICKER_BROWSE_BUTTON_WIDTH).abs() < 0.5,
        "expected 32px compact button inside narrow SettingsCard, got {compact_btn_w}"
    );
}

#[test]
fn win11_settings_reorderable_expander_with_text_inputs_conformance() {
    use unbound_abi::Dim;
    use unbound_app::settings::{
        ReorderableItemMeta, SettingsIconSlot, reduce_reorderable_list_event,
    };
    use unbound_icons::FluentIcon;
    use unbound_math::Rect;
    use unbound_widgets::{ReorderableListController, reorder_handle_key};
    use unbound_widgets::{SwitchDesc, TextInputDesc};

    const GROUP_KEY: u64 = 0x1665_A100;
    const LIST_KEY: u64 = 0x1665_A101;
    const EXP0_KEY: u64 = 0x1665_A102;
    const INPUT0_KEY: u64 = 0x1665_A103;
    const SUBROW0_KEY: u64 = 0x1665_A104;
    const ITEM0_ID: u64 = 0x1665_0001;

    struct ReorderExpanderState {
        controller: ReorderableListController,
        expanded: bool,
    }

    struct ReorderExpanderApp;
    impl Application for ReorderExpanderApp {
        type State = ReorderExpanderState;

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            ReorderExpanderState {
                controller: ReorderableListController::new(),
                expanded: true,
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            let metas = [ReorderableItemMeta::new(
                ITEM0_ID,
                "Mirror 1",
                state.expanded,
            )];
            let _ =
                reduce_reorderable_list_event(LIST_KEY, &mut state.controller, &metas, &event, ctx);
            if let AppEvent::Click { node, .. } = event {
                if node == EXP0_KEY {
                    state.expanded = !state.expanded;
                    return EventOutcome::new(DirtyFlags::ALL);
                }
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.settings_card_group(GROUP_KEY, |group| {
                group.reorderable(LIST_KEY, &state.controller, 1, |list| {
                    list.expander_with_header_control(
                        ITEM0_ID,
                        EXP0_KEY,
                        SettingsIconSlot::fluent(FluentIcon::Link),
                        "GitHub Mirror",
                        "#10 · https://mirror.example.invalid/",
                        state.expanded,
                        |header_right| {
                            header_right.switch(0x1665_A105, SwitchDesc::on(true));
                        },
                        |body| {
                            body.row(SUBROW0_KEY, "Target URL", "", |right, _| {
                                right.unscoped(|u| {
                                    u.text_input(
                                        INPUT0_KEY,
                                        TextInputDesc::new(Rect::ZERO).placeholder("https://..."),
                                    );
                                });
                            });
                        },
                    );
                });
            });
        }
    }

    let mut harness = HeadlessTestHarness::new(ReorderExpanderApp, 900, 600);
    harness.step_frames(1, 1.0 / 60.0);

    let rt = harness.runtime();
    let header_rect = rt.widget_rect(EXP0_KEY).expect("expander header rect");
    let handle_rect = rt
        .widget_rect(reorder_handle_key(LIST_KEY, ITEM0_ID))
        .expect("reorder handle rect");
    assert!(
        (handle_rect.origin.x - header_rect.origin.x - 17.0).abs() <= 2.5,
        "handle slot must be inset at dx=17px"
    );

    let sub_node = rt
        .world()
        .get(rt.world().find_key(SUBROW0_KEY).expect("subrow node"))
        .expect("subrow node data");
    assert_eq!(sub_node.desc.min_height, Dim::px(50.0));
    assert_eq!(sub_node.desc.padding.left, 59.0);
    assert_eq!(sub_node.desc.padding.right, 45.0);

    // 聚焦展开体内 TextInput 并发送 Esc / Enter，外层折叠卡保持展开态。
    harness.runtime_mut().context_mut().request_focus =
        Some((INPUT0_KEY, unbound_input::FocusCause::Keyboard));
    harness.runtime_mut().dispatch(AppEvent::Key {
        key: unbound_app::AppKey::Escape,
        pressed: true,
        modifiers: unbound_app::Modifiers::default(),
    });
    harness.runtime_mut().dispatch(AppEvent::Key {
        key: unbound_app::AppKey::Enter,
        pressed: true,
        modifiers: unbound_app::Modifiers::default(),
    });
    harness.step_frames(1, 1.0 / 60.0);
    assert!(
        harness.runtime().state().expanded,
        "Esc/Enter inside TextInput must not collapse SettingsExpander"
    );
}
