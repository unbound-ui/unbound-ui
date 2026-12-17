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
            geo::SETTINGS_TRAILING_EXPANDER_INSET,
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

#[test]
fn settings_container_unified_45px_alignment_dual_state_and_escape_hatch() {
    use unbound_abi::{Dim, RawNodeDesc};
    use unbound_app::{
        EventOutcome, SettingsCard, SettingsListItemCard, SettingsTrailingAlignment,
    };
    use unbound_math::Rect;
    use unbound_theme::typography::geometry as geo;
    use unbound_widgets::{
        ButtonDesc, ReorderableListController, SelectDesc, SettingsIconSlot, SwitchDesc,
    };

    const PAGE_KEY: u64 = 0x5200_0001;
    const SEC_KEY: u64 = 0x5200_0002;
    const CARD_KEY: u64 = 0x5200_0010;
    const CARD_CTRL_KEY: u64 = 0x5200_0011;
    const TOGGLE_KEY: u64 = 0x5200_0020;
    const TOGGLE_CTRL_KEY: u64 = 0x5200_0021;
    const FULL_KEY: u64 = 0x5200_0030;
    const FULL_ACT_KEY: u64 = 0x5200_0031;
    const FULL_BODY_KEY: u64 = 0x5200_0032;
    const SURF_KEY: u64 = 0x5200_0040;
    const CUSTOM_ROW_KEY: u64 = 0x5200_0041;
    const LIST_ITEM_KEY: u64 = 0x5200_0050;
    const LIST_CTRL_KEY: u64 = 0x5200_0051;
    const EXP_KEY: u64 = 0x5200_0060;
    const EXP_HDR_CTRL_KEY: u64 = 0x5200_0061;
    const EXP_SUB_KEY: u64 = 0x5200_0062;
    const EXP_SUB_CTRL_KEY: u64 = 0x5200_0063;
    const DRILL_KEY: u64 = 0x5200_0070;
    const DRILL_CTRL_KEY: u64 = 0x5200_0071;
    const REORDER_LIST_KEY: u64 = 0x5200_0080;
    const REORDER_CTRL_KEY: u64 = 0x5200_0081;
    const ESCAPE_CARD_KEY: u64 = 0x5200_0090;
    const ESCAPE_CTRL_KEY: u64 = 0x5200_0091;
    const COMPACT_CARD_KEY: u64 = 0x5200_00A0;
    const COMPACT_ROW_KEY: u64 = 0x5200_00A1;
    const STANDALONE_CARD_KEY: u64 = 0x5200_00B0;
    const STANDALONE_CTRL_KEY: u64 = 0x5200_00B1;
    const FORCE45_CARD_KEY: u64 = 0x5200_00C0;
    const FORCE45_CTRL_KEY: u64 = 0x5200_00C1;

    struct AlignState {
        reorder: ReorderableListController,
    }

    struct AlignApp;
    impl Application for AlignApp {
        type State = AlignState;

        fn init(&mut self, _: &mut AppContext) -> Self::State {
            AlignState {
                reorder: ReorderableListController::new(),
            }
        }

        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.col_stretch(0x5200_0000, 12.0, |root| {
                root.settings_page(PAGE_KEY, |page| {
                    page.section(SEC_KEY, "Unified Alignment", |sec| {
                        sec.card(
                            CARD_KEY,
                            SettingsIconSlot::ExplicitlyIconless,
                            "Standard Card",
                            "Aligned to 45px inside container",
                            |r, _| {
                                r.select(
                                    CARD_CTRL_KEY,
                                    SelectDesc::new(Rect::ZERO, vec!["A".into(), "B".into()]),
                                );
                            },
                        );
                        sec.toggle_card(
                            TOGGLE_KEY,
                            SettingsIconSlot::ExplicitlyIconless,
                            "Toggle Card",
                            "Aligned to 45px inside container",
                            |r, _| {
                                r.switch(TOGGLE_CTRL_KEY, SwitchDesc::new(Rect::ZERO, ""));
                            },
                        );
                        sec.full_width_card_with_action(
                            FULL_KEY,
                            SettingsIconSlot::ExplicitlyIconless,
                            "Full Width Card",
                            "Second row aligns to 45px inside container",
                            |r, _| {
                                r.button(FULL_ACT_KEY, ButtonDesc::label("Action"));
                            },
                            |slot, _| {
                                let fill = RawNodeDesc::container()
                                    .width(Dim::percent(100.0))
                                    .height(Dim::px(24.0));
                                slot.container(FULL_BODY_KEY, fill, |_| {});
                            },
                        );
                        sec.card_surface(SURF_KEY, |card| {
                            card.custom_row(CUSTOM_ROW_KEY, |row| {
                                row.text_muted(0x5200_0042, "Custom row", 13.0);
                            });
                        });
                        sec.list_item_card(
                            LIST_ITEM_KEY,
                            SettingsListItemCard::new(
                                SettingsIconSlot::ExplicitlyIconless,
                                "List Item",
                                ["v1.0"],
                            ),
                            |r| {
                                r.button(LIST_CTRL_KEY, ButtonDesc::label("Edit"));
                            },
                        );
                        sec.expander_with_header_control(
                            EXP_KEY,
                            SettingsIconSlot::ExplicitlyIconless,
                            "Expander",
                            "Header and body aligned to 45px",
                            true,
                            |hdr| {
                                hdr.switch(EXP_HDR_CTRL_KEY, SwitchDesc::new(Rect::ZERO, ""));
                            },
                            |body| {
                                body.row(EXP_SUB_KEY, "Sub Row", "Sub row control", |r, _| {
                                    r.switch(EXP_SUB_CTRL_KEY, SwitchDesc::new(Rect::ZERO, ""));
                                });
                            },
                        );
                        sec.drill_in_card(
                            DRILL_KEY,
                            SettingsIconSlot::ExplicitlyIconless,
                            "Drill In",
                            "Inline control aligned to 45px",
                            |r, _| {
                                r.switch(DRILL_CTRL_KEY, SwitchDesc::new(Rect::ZERO, ""));
                            },
                        );
                        sec.reorderable(REORDER_LIST_KEY, &state.reorder, 1, |rg| {
                            rg.card(
                                101,
                                SettingsIconSlot::ExplicitlyIconless,
                                "Reorder Card",
                                "Aligned to 45px",
                                |r, _| {
                                    r.unscoped(|u| {
                                        u.switch(REORDER_CTRL_KEY, SwitchDesc::new(Rect::ZERO, ""));
                                    });
                                },
                            );
                        });
                        // Escape hatch: Standalone17 inside container.
                        sec.with_trailing_alignment(
                            SettingsTrailingAlignment::Standalone17,
                            |escaped| {
                                escaped.card(
                                    ESCAPE_CARD_KEY,
                                    SettingsIconSlot::ExplicitlyIconless,
                                    "Escaped Card",
                                    "Forced 17px",
                                    |r, _| {
                                        r.switch(ESCAPE_CTRL_KEY, SwitchDesc::new(Rect::ZERO, ""));
                                    },
                                );
                            },
                        );
                        // Compact density inside container stays 16px.
                        sec.custom_row(COMPACT_CARD_KEY, |u| {
                            let mut compact = SettingsCard::new_compact(u, COMPACT_CARD_KEY);
                            compact.row(COMPACT_ROW_KEY, "Compact", "16px inset", |r, _| {
                                r.switch(0x5200_00A2, SwitchDesc::new(Rect::ZERO, ""));
                            });
                        });
                    });
                });

                // Standalone settings_card outside any settings container -> 17px.
                root.settings_card(STANDALONE_CARD_KEY, |card| {
                    card.row(
                        0x5200_00B2,
                        "Standalone Card",
                        "17px outside container",
                        |r, _| {
                            r.switch(STANDALONE_CTRL_KEY, SwitchDesc::new(Rect::ZERO, ""));
                        },
                    );
                });

                // Standalone settings_card with explicit Unified45 override -> 45px.
                root.settings_card(FORCE45_CARD_KEY, |card| {
                    card.set_trailing_alignment(SettingsTrailingAlignment::Unified45);
                    card.row(0x5200_00C2, "Forced 45px", "Explicit override", |r, _| {
                        r.switch(FORCE45_CTRL_KEY, SwitchDesc::new(Rect::ZERO, ""));
                    });
                });
            });
        }
    }

    let mut harness = HeadlessTestHarness::new(AlignApp, 960, 1200);
    harness.step_frames(2, 1.0 / 60.0);
    let rt = harness.runtime();

    let card_rect = rt.widget_rect(CARD_KEY).expect("card rect");
    let expected_right = card_rect.max().x - geo::SETTINGS_TRAILING_EXPANDER_INSET;

    for (name, ctrl_key) in [
        ("card", CARD_CTRL_KEY),
        ("toggle_card", TOGGLE_CTRL_KEY),
        ("full_width_action", FULL_ACT_KEY),
        ("full_width_body", FULL_BODY_KEY),
        ("list_item_card", LIST_CTRL_KEY),
        ("expander_header", EXP_HDR_CTRL_KEY),
        ("expander_subrow", EXP_SUB_CTRL_KEY),
        ("drill_in_card", DRILL_CTRL_KEY),
    ] {
        let r = rt.widget_rect(ctrl_key).expect(name);
        assert!(
            (r.max().x - expected_right).abs() <= 1.5,
            "{name} trailing right edge {:.2} must align with card_right - 45.0 ({expected_right:.2})",
            r.max().x
        );
    }

    // Reorderable card trailing control must also align to expected_right (45px inset).
    let reorder_ctrl_rect = rt.widget_rect(REORDER_CTRL_KEY).expect("reorderable ctrl");
    assert!(
        (reorder_ctrl_rect.max().x - expected_right).abs() <= 1.5,
        "reorderable card trailing right edge {:.2} must align with card_right - 45.0 ({expected_right:.2})",
        reorder_ctrl_rect.max().x
    );

    // custom_row inside card_surface in container uses 45.0px right padding.
    let custom_node = rt
        .world()
        .get(rt.world().find_key(CUSTOM_ROW_KEY).expect("custom row"))
        .unwrap();
    assert_eq!(
        custom_node.desc.padding.right,
        geo::SETTINGS_TRAILING_EXPANDER_INSET
    );

    // Escape hatch Standalone17 inside container -> 17.0px.
    let escape_card_rect = rt.widget_rect(ESCAPE_CARD_KEY).expect("escape card");
    let escape_ctrl_rect = rt.widget_rect(ESCAPE_CTRL_KEY).expect("escape ctrl");
    assert!(
        (escape_card_rect.max().x - escape_ctrl_rect.max().x - geo::SETTINGS_TRAILING_INSET).abs()
            <= 1.5,
        "Standalone17 escape hatch must place trailing control at 17px inset"
    );

    // Compact density inside container -> 16.0px.
    let compact_node = rt
        .world()
        .get(rt.world().find_key(COMPACT_ROW_KEY).expect("compact row"))
        .unwrap();
    assert_eq!(compact_node.desc.padding.right, 16.0);

    // Standalone card outside container -> 17.0px.
    let standalone_card_rect = rt
        .widget_rect(STANDALONE_CARD_KEY)
        .expect("standalone card");
    let standalone_ctrl_rect = rt
        .widget_rect(STANDALONE_CTRL_KEY)
        .expect("standalone ctrl");
    assert!(
        (standalone_card_rect.max().x
            - standalone_ctrl_rect.max().x
            - geo::SETTINGS_TRAILING_INSET)
            .abs()
            <= 1.5,
        "standalone settings_card outside container must keep 17px inset"
    );

    // Standalone card with Unified45 override -> 45.0px.
    let force45_card_rect = rt.widget_rect(FORCE45_CARD_KEY).expect("force45 card");
    let force45_ctrl_rect = rt.widget_rect(FORCE45_CTRL_KEY).expect("force45 ctrl");
    assert!(
        (force45_card_rect.max().x
            - force45_ctrl_rect.max().x
            - geo::SETTINGS_TRAILING_EXPANDER_INSET)
            .abs()
            <= 1.5,
        "Unified45 override outside container must align trailing control to 45px inset"
    );

    // Narrow viewport (< 440px) reflow -> 16.0px.
    let mut narrow_harness = HeadlessTestHarness::new(AlignApp, 380, 1200);
    narrow_harness.step_frames(2, 1.0 / 60.0);
    let nrt = narrow_harness.runtime();
    let narrow_list_node = nrt
        .world()
        .get(
            nrt.world()
                .find_key(LIST_ITEM_KEY)
                .expect("narrow list item"),
        )
        .unwrap();
    assert_eq!(
        narrow_list_node.desc.padding.right, 16.0,
        "narrow (< 440px) settings_list_item_card must fall back to 16.0px"
    );
    let narrow_custom_node = nrt
        .world()
        .get(
            nrt.world()
                .find_key(CUSTOM_ROW_KEY)
                .expect("narrow custom row"),
        )
        .unwrap();
    assert_eq!(
        narrow_custom_node.desc.padding.right, 16.0,
        "narrow (< 440px) custom_row must fall back to 16.0px"
    );
}

#[test]
fn settings_trailing_slot_semantic_widths_non_pollution_and_select_popup() {
    use unbound_abi::{Dim, RawNodeDesc};
    use unbound_app::{EventOutcome, select_popup_key};
    use unbound_math::Rect;
    use unbound_theme::typography::geometry as geo;
    use unbound_widgets::{
        ButtonDesc, ComboItem, ComboboxDesc, SelectDesc, SettingsIconSlot, SliderDesc,
        TextInputDesc,
    };

    const SEL_DEFAULT_KEY: u64 = 0x5300_0001;
    const COMBO_DEFAULT_KEY: u64 = 0x5300_0002;
    const INPUT_DEFAULT_KEY: u64 = 0x5300_0003;
    const SLIDER_DEFAULT_KEY: u64 = 0x5300_0004;
    const BTN_SHORT_KEY: u64 = 0x5300_0005;
    const SEL_EXPLICIT_DESC_KEY: u64 = 0x5300_0006;
    const INPUT_EXPLICIT_EXT_KEY: u64 = 0x5300_0007;
    const FULL_INPUT_KEY: u64 = 0x5300_0008;
    const FULL_SELECT_KEY: u64 = 0x5300_0009;
    const LONG_SEL_KEY: u64 = 0x5300_000A;

    struct SlotSizingApp;
    impl Application for SlotSizingApp {
        type State = ();

        fn init(&mut self, _: &mut AppContext) -> Self::State {}
        fn reduce(&mut self, _: &mut Self::State, _: AppEvent, _: &mut AppContext) -> EventOutcome {
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _: &Self::State, ui: &mut ViewBuilder<'_>) {
            ui.settings_page(0x5300_0000, |page| {
                page.section(0x5300_0100, "Slot Sizing", |sec| {
                    sec.card(
                        0x5300_0101,
                        SettingsIconSlot::ExplicitlyIconless,
                        "Select Default",
                        "Converges to 200px",
                        |r, _| {
                            r.select(
                                SEL_DEFAULT_KEY,
                                SelectDesc::new(Rect::ZERO, vec!["On".into(), "Off".into()]),
                            );
                        },
                    );
                    sec.card(
                        0x5300_0102,
                        SettingsIconSlot::ExplicitlyIconless,
                        "Combobox Default",
                        "Converges to 200px",
                        |r, _| {
                            r.combobox(
                                COMBO_DEFAULT_KEY,
                                ComboboxDesc::new(
                                    Rect::ZERO,
                                    vec![ComboItem::new("a", "A"), ComboItem::new("b", "B")],
                                ),
                            );
                        },
                    );
                    sec.card(
                        0x5300_0103,
                        SettingsIconSlot::ExplicitlyIconless,
                        "TextInput Default",
                        "Converges to 200px",
                        |r, _| {
                            r.text_input(INPUT_DEFAULT_KEY, TextInputDesc::new(Rect::ZERO));
                        },
                    );
                    sec.card(
                        0x5300_0104,
                        SettingsIconSlot::ExplicitlyIconless,
                        "Slider Default",
                        "Converges to 180px",
                        |r, _| {
                            r.slider(
                                SLIDER_DEFAULT_KEY,
                                SliderDesc::new(Rect::ZERO, "", 0.5, 0.0, 1.0),
                            );
                        },
                    );
                    sec.card(
                        0x5300_0105,
                        SettingsIconSlot::ExplicitlyIconless,
                        "Button Min Width",
                        "Short button gets >= 90px",
                        |r, _| {
                            r.button(BTN_SHORT_KEY, ButtonDesc::label("Go"));
                        },
                    );
                    sec.card(
                        0x5300_0106,
                        SettingsIconSlot::ExplicitlyIconless,
                        "Explicit Descriptor Width",
                        "Preserves 130px",
                        |r, _| {
                            r.select(
                                SEL_EXPLICIT_DESC_KEY,
                                SelectDesc::new(Rect::ZERO, vec!["A".into(), "B".into()])
                                    .with_width(130.0),
                            );
                        },
                    );
                    sec.card(
                        0x5300_0107,
                        SettingsIconSlot::ExplicitlyIconless,
                        "Explicit External Width",
                        "Preserves 150px",
                        |r, _| {
                            r.add_with_layout(
                                INPUT_EXPLICIT_EXT_KEY,
                                RawNodeDesc::container().width(Dim::px(150.0)),
                                TextInputDesc::new(Rect::ZERO),
                            );
                        },
                    );
                    sec.full_width_card(
                        0x5300_0108,
                        SettingsIconSlot::ExplicitlyIconless,
                        "Full Width Slot",
                        "Must not be polluted by trailing slot widths",
                        |slot, _| {
                            slot.text_input_fill(FULL_INPUT_KEY, TextInputDesc::new(Rect::ZERO));
                            slot.select(
                                FULL_SELECT_KEY,
                                SelectDesc::new(Rect::ZERO, vec!["Hi".into()]),
                            );
                        },
                    );
                    sec.card(
                        0x5300_0109,
                        SettingsIconSlot::ExplicitlyIconless,
                        "Long Option Select",
                        "Popup expands and aligns right-to-left without right overflow",
                        |r, _| {
                            r.select(
                                LONG_SEL_KEY,
                                SelectDesc::new(
                                    Rect::ZERO,
                                    vec![
                                        "Short".into(),
                                        "Ultra-long settings option label used to verify right-aligned popup expands leftward without viewport overflow".into(),
                                    ],
                                ),
                            );
                        },
                    );
                });
            });
        }
    }

    let mut harness = HeadlessTestHarness::new(SlotSizingApp, 960, 1100);
    harness.step_frames(2, 1.0 / 60.0);

    {
        let rt = harness.runtime();
        let sel_w = rt.widget_rect(SEL_DEFAULT_KEY).expect("select").width();
        assert!(
            (sel_w - geo::SETTINGS_SELECT_WIDTH).abs() <= 0.5,
            "select={sel_w}"
        );

        let combo_w = rt.widget_rect(COMBO_DEFAULT_KEY).expect("combo").width();
        assert!(
            (combo_w - geo::SETTINGS_SELECT_WIDTH).abs() <= 0.5,
            "combo={combo_w}"
        );

        let input_w = rt.widget_rect(INPUT_DEFAULT_KEY).expect("input").width();
        assert!(
            (input_w - geo::SETTINGS_INPUT_WIDTH).abs() <= 0.5,
            "input={input_w}"
        );

        let slider_w = rt.widget_rect(SLIDER_DEFAULT_KEY).expect("slider").width();
        assert!(
            (slider_w - geo::SETTINGS_SLIDER_WIDTH).abs() <= 0.5,
            "slider={slider_w}"
        );

        let btn_w = rt.widget_rect(BTN_SHORT_KEY).expect("btn").width();
        assert!(
            btn_w >= geo::SETTINGS_BUTTON_MIN_WIDTH - 0.5,
            "short button width {btn_w} must be >= {}",
            geo::SETTINGS_BUTTON_MIN_WIDTH
        );

        let exp_desc_w = rt
            .widget_rect(SEL_EXPLICIT_DESC_KEY)
            .expect("explicit desc select")
            .width();
        assert!(
            (exp_desc_w - 130.0).abs() <= 0.5,
            "explicit desc={exp_desc_w}"
        );

        let exp_ext_w = rt
            .widget_rect(INPUT_EXPLICIT_EXT_KEY)
            .expect("explicit ext input")
            .width();
        assert!((exp_ext_w - 150.0).abs() <= 0.5, "explicit ext={exp_ext_w}");

        let full_input_w = rt.widget_rect(FULL_INPUT_KEY).expect("full input").width();
        assert!(
            full_input_w > 400.0,
            "full_width_card text_input_fill must span full slot, got {full_input_w}"
        );

        let full_sel_node = rt
            .world()
            .get(
                rt.world()
                    .find_key(FULL_SELECT_KEY)
                    .expect("full select node"),
            )
            .unwrap();
        assert_eq!(
            full_sel_node.desc.width,
            Dim::AUTO,
            "full_width_card second-row select must not have trailing-slot Dim::px(200) injected"
        );
        let full_sel_w = rt
            .widget_rect(FULL_SELECT_KEY)
            .expect("full select")
            .width();
        assert!(
            full_sel_w > 400.0,
            "full_width_card short select must stretch across full slot instead of clamping to 200px, got {full_sel_w}"
        );
    }

    // Open the right-aligned long-option Select and verify popup expands & stays inside viewport.
    harness.runtime_mut().set_select_open(LONG_SEL_KEY, true);
    harness.step_frames(2, 1.0 / 60.0);

    let rt = harness.runtime();
    let trigger_rect = rt.widget_rect(LONG_SEL_KEY).expect("long select trigger");
    let popup_rect = rt
        .widget_rect(select_popup_key(LONG_SEL_KEY))
        .expect("long select popup");
    assert!(
        popup_rect.width() > trigger_rect.width() + 20.0,
        "popup width {:.1} must decouple and expand wider than trigger {:.1}",
        popup_rect.width(),
        trigger_rect.width()
    );
    assert!(
        popup_rect.max().x <= 960.0 - unbound_widgets::select::SELECT_POPUP_MARGIN + 0.5,
        "popup right edge {:.1} must stay within viewport safe margin",
        popup_rect.max().x
    );
    assert!(
        popup_rect.origin.x < trigger_rect.origin.x,
        "right-edge select popup must extend leftward (popup_x={:.1}, trigger_x={:.1})",
        popup_rect.origin.x,
        trigger_rect.origin.x
    );
}
