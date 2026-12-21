//! 声明式易用性验收测试（Phase 3 / M9）。
//!
//! 验证内容：
//! 1. 多层嵌套布局（column -> row -> widgets）通过 Taffy 计算出有效世界坐标。
//! 2. 发出文本控件时，FrameReport 图集上传包含字形纹理更新。
//! 3. 分发指针与文本事件自动更新 WidgetStateStore 与脏标志。

use unbound_app::ImeUpdate;
use unbound_app::prelude::*;
use unbound_input::PointerButton;
use unbound_math::Vec2;

const BTN_KEY: u64 = 1001;
const CHK_KEY: u64 = 1002;
const SWI_KEY: u64 = 1003;
const TXT_KEY: u64 = 1004;

// `ui_key!` 按源码行列生成键，`view()` 与断言各写一次会得到两个不同的键；
// 标题栏插槽需要在两处引用同一控件，故固定为显式常量。
const TB_SLOT_BASE: u64 = const_fnv1a_hash(file!(), 0, 0);
const TB_LEFT_BADGE: u64 = mix_key(TB_SLOT_BASE, 1);
const TB_CENTER_SEARCH: u64 = mix_key(TB_SLOT_BASE, 2);
const TB_ACTION_THEME: u64 = mix_key(TB_SLOT_BASE, 3);

#[derive(Default)]
struct DeclarativeApp;

struct DeclarativeAppState {
    counter: u32,
    /// 应用层收到的输入法事件计数；控件消费后这里必须保持为零。
    ime_events: u32,
}

impl Application for DeclarativeApp {
    type State = DeclarativeAppState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        DeclarativeAppState {
            counter: 0,
            ime_events: 0,
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        match event {
            AppEvent::Click { node, .. } if node == BTN_KEY => {
                state.counter += 1;
                EventOutcome::new(DirtyFlags::PAINT | DirtyFlags::LAYOUT)
            }
            AppEvent::Ime { .. } => {
                state.ime_events += 1;
                EventOutcome::new(DirtyFlags::PAINT)
            }
            _ => EventOutcome::new(DirtyFlags::NONE),
        }
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
        view.column(ui_key!("main_col"), |col| {
            col.row(ui_key!("row1"), |row| {
                row.button(
                    BTN_KEY,
                    ButtonDesc::label("Click Me").variant(ButtonVariant::Primary),
                );
                row.checkbox(CHK_KEY, CheckboxDesc::labeled("Accept Terms", false));
            });

            col.switch(SWI_KEY, SwitchDesc::on(false));

            col.text_input(TXT_KEY, TextInputDesc::text("").placeholder("Type here..."));

            col.card(ui_key!("card"), CardDesc::default(), |card| {
                card.button(
                    ui_key!("counter_btn"),
                    ButtonDesc::label(format!("Count: {}", state.counter)),
                );
            });
        });
    }
}

#[test]
fn test_declarative_layout_and_world_coordinates() {
    let mut runtime = AppRuntime::new(DeclarativeApp, Vec2::new(800.0, 600.0));
    let report = runtime.frame(0.0);

    // 1. 场景应包含图元
    assert!(
        report.primitives > 0,
        "Scene primitives count should be non-zero"
    );

    // 2. 按钮、复选框与输入框均含文本，字形图集上传应非空
    assert!(
        !report.atlas_uploads.is_empty(),
        "FrameReport::atlas_uploads should contain glyph uploads for text widgets"
    );

    // 3. 验证已挂载控件拥有有效的世界坐标
    let btn_rect = runtime.widget_rect(BTN_KEY);
    let chk_rect = runtime.widget_rect(CHK_KEY);
    let swi_rect = runtime.widget_rect(SWI_KEY);
    let txt_rect = runtime.widget_rect(TXT_KEY);

    assert!(btn_rect.is_some(), "Button should be mounted");
    assert!(chk_rect.is_some(), "Checkbox should be mounted");
    assert!(swi_rect.is_some(), "Switch should be mounted");
    assert!(txt_rect.is_some(), "TextInput should be mounted");

    let btn = btn_rect.unwrap();
    let chk = chk_rect.unwrap();
    let swi = swi_rect.unwrap();
    let txt = txt_rect.unwrap();

    // 检查尺寸非零
    assert!(btn.width() > 0.0, "Button width must be positive");
    assert!(btn.height() > 0.0, "Button height must be positive");

    // 行布局：复选框应位于按钮右侧
    assert!(
        chk.min().x >= btn.max().x,
        "Checkbox should be to the right of button: chk.x={}, btn.max_x={}",
        chk.min().x,
        btn.max().x
    );

    // 列布局：开关应位于第一行下方
    assert!(
        swi.min().y >= btn.max().y,
        "Switch should be below button: swi.y={}, btn.max_y={}",
        swi.min().y,
        btn.max().y
    );

    // 列布局：文本输入框应位于开关下方
    assert!(
        txt.min().y >= swi.max().y,
        "TextInput should be below switch: txt.y={}, swi.max_y={}",
        txt.min().y,
        swi.max().y
    );
}

#[test]
fn test_automatic_widget_state_store_and_reduction() {
    let mut runtime = AppRuntime::new(DeclarativeApp, Vec2::new(800.0, 600.0));
    let _ = runtime.frame(0.0);

    let chk_rect = runtime.widget_rect(CHK_KEY).expect("Checkbox mounted");
    let swi_rect = runtime.widget_rect(SWI_KEY).expect("Switch mounted");
    let txt_rect = runtime.widget_rect(TXT_KEY).expect("TextInput mounted");

    // 1. WidgetStateStore 中的初始状态应为默认值（未勾选、关闭、空文本）
    assert_eq!(
        runtime.state_store().get::<CheckState>(CHK_KEY).copied(),
        Some(CheckState::Unchecked)
    );
    assert_eq!(
        runtime.state_store().get::<bool>(SWI_KEY).copied(),
        Some(false)
    );

    // 2. 点击复选框
    let chk_center = Vec2::new(chk_rect.min().x + 10.0, chk_rect.min().y + 10.0);
    runtime.pointer_move(chk_center);
    let dirty = runtime.pointer_down(chk_center, PointerButton::Left);
    assert!(dirty.contains(DirtyFlags::PAINT));
    let _ = runtime.pointer_up(chk_center, PointerButton::Left);

    // 复选框状态此时应切换为 Checked！
    assert_eq!(
        runtime.state_store().get::<CheckState>(CHK_KEY).copied(),
        Some(CheckState::Checked),
        "Checkbox should be checked after click"
    );

    // 3. 点击开关
    let swi_center = Vec2::new(swi_rect.min().x + 10.0, swi_rect.min().y + 10.0);
    runtime.pointer_move(swi_center);
    let dirty = runtime.pointer_down(swi_center, PointerButton::Left);
    assert!(dirty.contains(DirtyFlags::PAINT));
    let _ = runtime.pointer_up(swi_center, PointerButton::Left);

    // 开关状态此时应切换为 true！
    assert_eq!(
        runtime.state_store().get::<bool>(SWI_KEY).copied(),
        Some(true),
        "Switch should be on after click"
    );

    // 4. 点击文本输入框聚焦，然后发送文本输入
    let txt_center = Vec2::new(txt_rect.min().x + 20.0, txt_rect.min().y + 10.0);
    runtime.pointer_move(txt_center);
    let _ = runtime.pointer_down(txt_center, PointerButton::Left);
    let _ = runtime.pointer_up(txt_center, PointerButton::Left);

    // 发送字符串 "Hello"
    let _ = runtime.text("Hello");

    assert_eq!(
        runtime
            .state_store()
            .get::<TextEditState>(TXT_KEY)
            .map(|s| s.text().to_string()),
        Some("Hello".to_string()),
        "TextInput should contain typed text"
    );

    // 5. 测试按钮点击分发至 app.reduce
    let btn_rect = runtime.widget_rect(BTN_KEY).expect("Button mounted");
    let btn_center = Vec2::new(btn_rect.min().x + 10.0, btn_rect.min().y + 10.0);
    runtime.pointer_move(btn_center);
    let _ = runtime.pointer_down(btn_center, PointerButton::Left);
    let _ = runtime.pointer_up(btn_center, PointerButton::Left);

    // 重新渲染并断言应用计数器已更新
    let _ = runtime.frame(1.0 / 60.0);
    assert_eq!(
        runtime.state().counter,
        1,
        "App counter should increment after button click"
    );
}

#[test]
fn ime_updates_are_consumed_by_the_focused_text_input_exactly_once() {
    let mut runtime = AppRuntime::new(DeclarativeApp, Vec2::new(800.0, 600.0));
    let _ = runtime.frame(0.0);

    let txt_rect = runtime.widget_rect(TXT_KEY).expect("TextInput mounted");
    let txt_center = Vec2::new(txt_rect.min().x + 20.0, txt_rect.min().y + 10.0);
    runtime.pointer_move(txt_center);
    let _ = runtime.pointer_down(txt_center, PointerButton::Left);
    let _ = runtime.pointer_up(txt_center, PointerButton::Left);

    // 组合文本进入控件缓冲区，而不是以“待提交”形式滞留在平台层。
    let _ = runtime.ime(ImeUpdate {
        enabled: true,
        preedit: "nihao".into(),
        cursor_range: None,
        commit: None,
        cancelled: false,
    });
    assert_eq!(
        runtime
            .state_store()
            .get::<TextEditState>(TXT_KEY)
            .map(|s| s.text().to_string()),
        Some("nihao".to_string()),
        "the composition must be visible in the buffer"
    );

    // 提交替换组合区间：整条链路上恰好插入一次。
    let _ = runtime.ime(ImeUpdate {
        enabled: false,
        preedit: String::new(),
        cursor_range: None,
        commit: Some("nihao".into()),
        cancelled: false,
    });
    assert_eq!(
        runtime
            .state_store()
            .get::<TextEditState>(TXT_KEY)
            .map(|s| s.text().to_string()),
        Some("nihao".to_string()),
        "a commit must replace the composition instead of appending"
    );

    // 控件消费后应用层不得再收到同一次输入法更新。
    assert_eq!(runtime.state().ime_events, 0);
}

// ---------------------------------------------------------------------------
// 默认标题栏：与 showcase 顶栏一致，铺满视口且窗口按钮锚定右边缘。
// ---------------------------------------------------------------------------

#[derive(Default)]
struct TitleBarApp;

impl Application for TitleBarApp {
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

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        view.column(ui_key!("title_bar_root"), |col| {
            col.title_bar("Title Bar Layout");
        });
    }
}

#[test]
fn default_title_bar_spans_viewport_and_anchors_window_buttons_right() {
    let mut runtime = AppRuntime::new(TitleBarApp, Vec2::new(900.0, 600.0));
    let _ = runtime.frame(0.0);

    let drag = runtime
        .widget_rect(TITLE_BAR_DRAG_ID)
        .expect("title bar drag surface must be mounted");
    assert!(
        (drag.size.x - 900.0).abs() < 0.01,
        "the title bar must span the viewport width, got {drag:?}"
    );
    assert!(
        (drag.size.y - TITLE_BAR_HEIGHT).abs() < 0.01,
        "the title bar height must come from the descriptor, got {drag:?}"
    );
    assert_eq!(drag.origin.y, 0.0);

    let close = runtime
        .widget_rect(TITLE_BAR_CLOSE_ID)
        .expect("close button must be mounted");
    let maximize = runtime
        .widget_rect(TITLE_BAR_MAXIMIZE_ID)
        .expect("maximize button must be mounted");
    let minimize = runtime
        .widget_rect(TITLE_BAR_MINIMIZE_ID)
        .expect("minimize button must be mounted");
    assert!(
        (close.max().x - 900.0).abs() <= 1.0,
        "the close button must hug the right edge, got {close:?}"
    );
    assert!(minimize.max().x <= maximize.origin.x + 0.01);
    assert!(maximize.max().x <= close.origin.x + 0.01);
    assert!(
        minimize.origin.x > 450.0,
        "the caption button chain must sit in the right half, got {minimize:?}"
    );

    let title = runtime
        .widget_rect(unbound_app::mix_key(TITLE_BAR_DRAG_ID, 3))
        .expect("title badge must be mounted");
    assert!(
        title.max().x < minimize.origin.x,
        "the title must not overlap caption buttons, got {title:?} / {minimize:?}"
    );
}

struct CustomTitleBarApp;

impl Application for CustomTitleBarApp {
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

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
        view.column(ui_key!("custom_tb_root"), |col| {
            col.title_bar_custom(
                TitleBarDesc::new("Custom Shell").height(48.0),
                TitleBarSlots::default()
                    .left(|l| {
                        l.badge(TB_LEFT_BADGE, BadgeDesc::label("Beta"));
                    })
                    .center(|c| {
                        c.badge(TB_CENTER_SEARCH, BadgeDesc::label("Search..."));
                    })
                    .actions(|a| {
                        a.button(TB_ACTION_THEME, ButtonDesc::label("Theme"));
                    }),
            );
        });
    }
}

#[test]
fn custom_title_bar_supports_slots_and_showcase_caption_width() {
    let mut runtime = AppRuntime::new(CustomTitleBarApp, Vec2::new(1000.0, 640.0));
    runtime.context_mut().window_maximized = true;
    let _ = runtime.frame(0.0);

    let close = runtime.widget_rect(TITLE_BAR_CLOSE_ID).expect("close");
    let max = runtime.widget_rect(TITLE_BAR_MAXIMIZE_ID).expect("max");
    let min = runtime.widget_rect(TITLE_BAR_MINIMIZE_ID).expect("min");
    assert!((close.size.x - TITLE_BAR_CAPTION_WIDTH).abs() < 0.01);
    assert!((max.size.x - TITLE_BAR_CAPTION_WIDTH).abs() < 0.01);
    assert!((min.size.x - TITLE_BAR_CAPTION_WIDTH).abs() < 0.01);

    let action = runtime.widget_rect(TB_ACTION_THEME).expect("custom action");
    assert!(
        action.max().x <= min.origin.x + 0.01,
        "custom action buttons must sit left of minimize: {action:?} / {min:?}"
    );
    assert!(runtime.widget_rect(TB_LEFT_BADGE).is_some());
    assert!(runtime.widget_rect(TB_CENTER_SEARCH).is_some());
}

// ---------------------------------------------------------------------------
// 循环内无参 `ui_key!()` 子树保留、滚动坐标同步、模态滚轮隔离与缩放上下文回归测试
// ---------------------------------------------------------------------------

struct LoopAndScrollProbe {
    progress: f32,
    show_modal: bool,
    observed_scale: f32,
    observed_osd: f32,
    clicked_row: Option<usize>,
}

impl Default for LoopAndScrollProbe {
    fn default() -> Self {
        Self {
            progress: 0.2,
            show_modal: false,
            observed_scale: 1.0,
            observed_osd: 0.0,
            clicked_row: None,
        }
    }
}

struct LoopAndScrollApp;

const LOOP_SCROLL_KEY: u64 = 77_001;
const LOOP_SLIDER_KEY: u64 = 77_002;
const LOOP_PROG_KEY: u64 = 77_003;
const LOOP_ROW_BTN_BASE: usize = 78_000;

impl Application for LoopAndScrollApp {
    type State = LoopAndScrollProbe;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        LoopAndScrollProbe::default()
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::Click { node, .. } = event {
            for idx in 0..8 {
                if node == ui_key!(LOOP_ROW_BTN_BASE + idx) {
                    state.clicked_row = Some(idx);
                    return EventOutcome::stopping(DirtyFlags::PAINT);
                }
            }
        }
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
        let _ = (state.observed_scale, state.observed_osd);
        view.column(ui_key!("loop_scroll_root"), |root| {
            root.progress(LOOP_PROG_KEY, ProgressDesc::bar(state.progress));
            root.scroll_view(
                LOOP_SCROLL_KEY,
                ScrollViewConfig::vertical().layout(
                    RawNodeDesc::container()
                        .width(Dim::px(400.0))
                        .height(Dim::px(180.0)),
                ),
                |sv| {
                    for idx in 0..8 {
                        // 外层容器使用索引键，但内层容器与文本特意使用无参 `ui_key!()`，
                        // 验证同帧重复键去重不会误删前序循环项的子树。
                        sv.sunken_box(ui_key!(79_000usize + idx), 8.0, 4.0, |card| {
                            card.row_between(ui_key!(), |row| {
                                row.text_primary(ui_key!(), format!("Row {idx}"), 13.0, 500);
                                row.button(
                                    ui_key!(LOOP_ROW_BTN_BASE + idx),
                                    ButtonDesc::label("Run").size(ButtonSize::Sm),
                                );
                            });
                        });
                    }
                    sv.slider(LOOP_SLIDER_KEY, SliderDesc::range(0.0, 100.0, 10.0));
                },
            );

            if state.show_modal {
                root.modal_scrim(
                    ui_key!("test_modal_scrim"),
                    ui_key!("test_modal_dlg"),
                    260.0,
                    140.0,
                    |dlg| {
                        dlg.text_primary(ui_key!(), "Modal Body", 14.0, 600);
                    },
                );
            }
        });
    }
}

#[test]
fn loop_with_bare_ui_key_preserves_all_subtrees_and_button_rects() {
    let mut rt = AppRuntime::new(LoopAndScrollApp, Vec2::new(600.0, 400.0));
    let _ = rt.frame(0.0);

    let mut prev_y = -1.0_f32;
    for idx in 0..8 {
        let btn_rect = rt
            .widget_rect(ui_key!(LOOP_ROW_BTN_BASE + idx))
            .expect("every loop button must stay mounted in world");
        assert!(
            btn_rect.width() >= 26.0 && btn_rect.height() >= 24.0,
            "row {idx} button rect collapsed: {btn_rect:?}"
        );
        assert!(
            btn_rect.origin.y > prev_y,
            "row {idx} button y ({}) must increase monotonically after {}",
            btn_rect.origin.y,
            prev_y
        );
        prev_y = btn_rect.origin.y;
    }
}

#[test]
fn scrolled_scroll_view_translates_mounted_widget_rects_and_blocks_background_wheel_under_modal() {
    let mut rt = AppRuntime::new(LoopAndScrollApp, Vec2::new(600.0, 400.0));
    let _ = rt.frame(0.0);

    let before_btn0 = rt.widget_rect(ui_key!(LOOP_ROW_BTN_BASE)).unwrap();
    // 在滚动视口内向下滚动滚轮
    let _ = rt.wheel(Vec2::new(120.0, 100.0), Vec2::new(0.0, -2.0));
    let _ = rt.frame(0.016);
    let after_btn0 = rt.widget_rect(ui_key!(LOOP_ROW_BTN_BASE)).unwrap();
    assert!(
        after_btn0.origin.y < before_btn0.origin.y - 40.0,
        "mounted widget rect must translate with ScrollView offset: before={before_btn0:?}, after={after_btn0:?}"
    );

    // 开启模态遮罩后，在模态框上方滚动滚轮不得继续滚动背景 ScrollView
    let offset_before_modal = rt
        .state_store()
        .get::<unbound_widgets::ScrollState>(LOOP_SCROLL_KEY)
        .unwrap()
        .offset();
    rt.state_mut().show_modal = true;
    rt.invalidate();
    let _ = rt.frame(0.016);
    let _ = rt.wheel(Vec2::new(300.0, 200.0), Vec2::new(0.0, -3.0));
    let _ = rt.frame(0.016);
    let offset_after_modal = rt
        .state_store()
        .get::<unbound_widgets::ScrollState>(LOOP_SCROLL_KEY)
        .unwrap()
        .offset();
    assert_eq!(
        offset_before_modal, offset_after_modal,
        "wheel over a modal portal must not scroll background ScrollView"
    );
}

#[test]
fn progress_syncs_state_across_frames_and_context_exposes_ui_scale() {
    let mut rt = AppRuntime::new(LoopAndScrollApp, Vec2::new(600.0, 400.0));
    let _ = rt.frame(0.0);
    let initial_prog = rt
        .state_store()
        .get::<unbound_widgets::ProgressState>(LOOP_PROG_KEY)
        .unwrap()
        .shown();
    assert!((initial_prog - 0.2).abs() < 1e-4);

    rt.state_mut().progress = 0.85;
    let snapped = rt.context_mut().set_ui_scale(1.5);
    assert!((snapped - 1.5).abs() < 1e-4);
    assert!(rt.context().scale_osd_remaining > 1.0);
    rt.invalidate();
    let _ = rt.frame(0.016);

    let updated_prog = rt
        .state_store()
        .get::<unbound_widgets::ProgressState>(LOOP_PROG_KEY)
        .unwrap()
        .shown();
    assert!(
        (updated_prog - 0.85).abs() < 1e-4,
        "ProgressDesc must sync external progress updates into WidgetStateStore"
    );
}

#[test]
fn ui_scale_and_os_scale_sync_viewport_immediately_and_keep_titlebar_buttons_in_bounds() {
    struct ScaleAndTitleBarApp;
    impl Application for ScaleAndTitleBarApp {
        type State = ();
        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}
        fn reduce(
            &mut self,
            _state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            if let AppEvent::Key {
                key: AppKey::Character('='),
                pressed: true,
                modifiers,
            } = event
            {
                if modifiers.ctrl {
                    ctx.step_ui_scale(1);
                    return EventOutcome::stopping(DirtyFlags::ALL);
                }
            }
            EventOutcome::new(DirtyFlags::NONE)
        }
        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.title_bar_custom(
                unbound_widgets::TitleBarDesc::new("Scale Test").height(46.0),
                unbound_app::TitleBarSlots::default()
                    .left(|left| {
                        left.badge(
                            ui_key!("left_badge"),
                            BadgeDesc::label("Session Online").primary(),
                        );
                    })
                    .center(|center| {
                        center.text_input(
                            ui_key!("center_search"),
                            unbound_widgets::TextInputDesc::text("")
                                .placeholder("Search shaders, textures, pipelines..."),
                        );
                    })
                    .actions(|actions| {
                        actions.button(
                            ui_key!("act_btn_1"),
                            ButtonDesc::label("Tasks (3)").size(ButtonSize::Sm),
                        );
                        actions.button(
                            ui_key!("act_btn_2"),
                            ButtonDesc::label("Floating").size(ButtonSize::Sm),
                        );
                        actions.button(
                            ui_key!("act_btn_3"),
                            ButtonDesc::label("Theme").size(ButtonSize::Sm),
                        );
                    }),
            );
        }
    }

    let mut rt = AppRuntime::new(ScaleAndTitleBarApp, Vec2::new(1440.0, 900.0));
    let _ = rt.frame(0.0);
    assert_eq!(rt.context().viewport, Vec2::new(1440.0, 900.0));

    // Ctrl + '=' in reduce must immediately recompute logical viewport in the SAME frame
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    let _ = rt.key(AppKey::Character('='), true, ctrl);
    let _ = rt.frame(0.016);
    assert!((rt.context().ui_scale - 1.25).abs() < 1e-4);
    assert!(
        (rt.context().viewport.x - (1440.0 / 1.25)).abs() < 0.5
            && (rt.context().viewport.y - (900.0 / 1.25)).abs() < 0.5,
        "viewport must update in the same frame after step_ui_scale: {:?}",
        rt.context().viewport
    );

    // Verify 200% zoom (ui_scale = 2.0) keeps caption buttons inside logical viewport [0, 720]
    rt.context_mut().set_ui_scale(2.0);
    let _ = rt.frame(0.016);
    assert!((rt.context().viewport.x - 720.0).abs() < 0.5);
    let close_rect = rt
        .widget_rect(unbound_widgets::TITLE_BAR_CLOSE_ID)
        .expect("close button mounted");
    let min_rect = rt
        .widget_rect(unbound_widgets::TITLE_BAR_MINIMIZE_ID)
        .expect("minimize button mounted");
    assert!(
        close_rect.max().x <= rt.context().viewport.x + 0.5,
        "close button must not overflow right edge at 200% zoom: close={close_rect:?}, viewport={:?}",
        rt.context().viewport
    );
    assert!(
        min_rect.origin.x >= 68.0,
        "caption buttons must leave room for left slot at 200% zoom: min={min_rect:?}"
    );

    // Verify OS DPI + UI scale combined via sync_physical_viewport
    let dirty = rt.sync_physical_viewport(Vec2::new(1920.0, 1080.0), 1.5);
    assert!(dirty.needs_rebuild());
    let vp = rt.context().viewport;
    assert!((rt.context().effective_scale() - 3.0).abs() < 1e-4);
    assert!((vp.x - 640.0).abs() < 0.5 && (vp.y - 360.0).abs() < 0.5);
}

#[test]
fn ime_commit_notifies_unbound_app_so_sync_text_updates_immediately() {
    const INPUT_KEY: u64 = 9101;

    #[derive(Default)]
    struct SyncTextApp;

    struct SyncTextState {
        synced: String,
        ime_events: u32,
        text_events_consumed: Vec<bool>,
    }

    impl Application for SyncTextApp {
        type State = SyncTextState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            SyncTextState {
                synced: String::new(),
                ime_events: 0,
                text_events_consumed: Vec::new(),
            }
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Ime { .. } => {
                    state.ime_events += 1;
                }
                AppEvent::Text { .. } => {
                    state.text_events_consumed.push(ctx.is_widget_consumed());
                }
                _ => {}
            }
            if ctx.sync_text(INPUT_KEY, &mut state.synced) {
                return EventOutcome::new(DirtyFlags::PAINT);
            }
            EventOutcome::new(DirtyFlags::NONE)
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(9100, |col| {
                col.text_input(INPUT_KEY, TextInputDesc::text(""));
            });
        }
    }

    let mut rt = AppRuntime::new(SyncTextApp, Vec2::new(600.0, 400.0));
    let _ = rt.frame(0.0);
    rt.focus_node(Some(INPUT_KEY));

    // 预编辑阶段仍由控件独占吸收，不触发应用层 AppEvent::Ime，也不提前污染已同步业务字段。
    let _ = rt.ime(ImeUpdate {
        enabled: true,
        preedit: "pin".into(),
        cursor_range: Some((3, 3)),
        commit: None,
        cancelled: false,
    });
    assert_eq!(rt.state().ime_events, 0);
    assert!(rt.state().synced.is_empty());
    assert!(rt.context().ime_preedit_active());

    // 提交阶段控件内部文本更新后，未绑定 form_bindings 的应用层立即收到 AppEvent::Text 并通过 sync_text 同步。
    let _ = rt.ime(ImeUpdate {
        enabled: false,
        preedit: String::new(),
        cursor_range: None,
        commit: Some("hello".into()),
        cancelled: false,
    });
    assert_eq!(rt.state().ime_events, 0);
    assert_eq!(rt.state().text_events_consumed, vec![true]);
    assert_eq!(rt.state().synced, "hello");
    assert_eq!(
        rt.state_store()
            .get::<TextEditState>(INPUT_KEY)
            .map(TextEditState::text),
        Some("hello")
    );
}

#[test]
fn app_context_is_text_input_active_covers_all_editable_controls_and_ime() {
    use unbound_widgets::{
        AddressBarDesc, AddressBarState, NavigationViewDesc, NavigationViewState, PasswordBoxDesc,
        TextAreaState,
    };

    const BTN_K: u64 = 9201;
    const EDIT_K: u64 = 9202;
    const RO_K: u64 = 9203;
    const PWD_K: u64 = 9204;
    const ADDR_K: u64 = 9205;
    const NAV_K: u64 = 9206;
    const AREA_K: u64 = 9207;

    #[derive(Default)]
    struct EditableProbeApp;

    impl Application for EditableProbeApp {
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

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(9200, |col| {
                col.button(BTN_K, ButtonDesc::label("Action"));
                col.text_input(EDIT_K, TextInputDesc::text(""));
                col.text_input(RO_K, TextInputDesc::text("readonly").read_only(true));
                col.add(
                    PWD_K,
                    PasswordBoxDesc::new(unbound_math::Rect::new(0.0, 0.0, 200.0, 32.0)),
                );
                col.add(
                    ADDR_K,
                    AddressBarDesc::new(
                        unbound_math::Rect::new(0.0, 0.0, 420.0, 34.0),
                        vec!["Root".to_owned()],
                    ),
                );
                col.add(
                    NAV_K,
                    NavigationViewDesc::new(
                        unbound_math::Rect::new(0.0, 0.0, 600.0, 320.0),
                        Vec::new(),
                    ),
                );
            });
        }
    }

    let mut rt = AppRuntime::new(EditableProbeApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    // 无焦点与普通按钮均不可编辑。
    assert!(!rt.context().is_text_input_active());
    rt.focus_node(Some(BTN_K));
    assert!(!rt.context().is_text_input_active());

    // 可编辑 TextInput / PasswordBox / TextArea 均返回 true；只读 TextInput 返回 false。
    rt.focus_node(Some(EDIT_K));
    assert!(rt.context().is_text_input_active());

    rt.focus_node(Some(RO_K));
    assert!(!rt.context().is_text_input_active());

    rt.focus_node(Some(PWD_K));
    assert!(rt.context().is_text_input_active());

    let _ = rt
        .context()
        .state_store_mut()
        .entry::<TextAreaState>(AREA_K);
    rt.invalidate();
    let _ = rt.frame(0.016);
    rt.focus_node(Some(AREA_K));
    assert!(rt.context().is_text_input_active());

    // AddressBar 仅在编辑态或内联搜索聚焦态返回 true（状态切换后跑一帧刷新 FocusTree）。
    rt.focus_node(Some(ADDR_K));
    assert!(!rt.context().is_text_input_active());
    rt.context()
        .state_store_mut()
        .entry::<AddressBarState>(ADDR_K)
        .editing = true;
    rt.invalidate();
    let _ = rt.frame(0.032);
    assert!(rt.context().is_text_input_active());
    {
        let mut store = rt.context().state_store_mut();
        let st = store.entry::<AddressBarState>(ADDR_K);
        st.editing = false;
        st.search_focused = true;
    }
    rt.invalidate();
    let _ = rt.frame(0.048);
    assert!(rt.context().is_text_input_active());

    // NavigationView 仅在搜索框聚焦态返回 true。
    rt.focus_node(Some(NAV_K));
    assert!(!rt.context().is_text_input_active());
    rt.context()
        .state_store_mut()
        .entry::<NavigationViewState>(NAV_K)
        .search_focused = true;
    rt.invalidate();
    let _ = rt.frame(0.064);
    assert!(rt.context().is_text_input_active());

    // TextInput 作用域或 IME 预编辑活跃时，即便无焦点也返回 true。
    rt.focus_node(None);
    assert!(!rt.context().is_text_input_active());

    rt.set_key_context(Some("TextInput"));
    assert!(rt.context().is_text_input_active());
    rt.set_key_context(None);
    assert!(!rt.context().is_text_input_active());

    let _ = rt.ime(ImeUpdate {
        enabled: true,
        preedit: "abc".into(),
        cursor_range: None,
        commit: None,
        cancelled: false,
    });
    assert!(rt.context().is_ime_composing());
    assert!(rt.context().is_text_input_active());
}

#[test]
fn test_controlled_checkbox_widget_uses_measured_intrinsic_width() {
    const LONG_CHK_KEY: u64 = 9301;

    #[derive(Default)]
    struct ControlledCheckboxApp;

    impl Application for ControlledCheckboxApp {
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

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.row(9300, |ui| {
                ui.widget(
                    LONG_CHK_KEY,
                    RawNodeDesc::container(),
                    WidgetSpec::UiWidget(std::sync::Arc::new(CheckboxDesc::new(
                        Rect::ZERO,
                        "A sufficiently long controlled checkbox label exceeding 120px",
                    ))),
                );
            });
        }
    }

    let mut rt = AppRuntime::new(ControlledCheckboxApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    let rect = rt
        .widget_rect(LONG_CHK_KEY)
        .expect("controlled checkbox should be laid out");
    assert!(
        rect.width() > 120.0,
        "controlled checkbox width should exceed hardcoded 120px, got {}",
        rect.width()
    );
    assert!(
        rect.width() < 800.0,
        "controlled checkbox width should come from text measurement rather than viewport stretch, got {}",
        rect.width()
    );
}

#[test]
fn desktop_key_input_delivers_key_then_text_and_respects_consumed_and_modifiers() {
    const INPUT_KEY: u64 = 9401;

    #[derive(Default)]
    struct KeyChainApp;

    #[derive(Default)]
    struct KeyChainState {
        events: Vec<String>,
    }

    impl Application for KeyChainApp {
        type State = KeyChainState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            KeyChainState::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            match event {
                AppEvent::Key { key, pressed, .. } => {
                    state.events.push(format!("key:{key:?}:{pressed}"));
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                AppEvent::Text { text } => {
                    state.events.push(format!("text:{text}"));
                    EventOutcome::new(DirtyFlags::PAINT)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(9400, |ui| {
                ui.text_input(INPUT_KEY, TextInputDesc::text(""));
            });
        }
    }

    let mut rt = AppRuntime::new(KeyChainApp, Vec2::new(640.0, 320.0));
    let _ = rt.frame(0.0);

    let plain = Modifiers::default();
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };

    // 1. 未聚焦输入控件时，dispatch_desktop_key_input 应按 Key -> Text 顺序投递可打印字符与空格。
    let _ = rt.dispatch_desktop_key_input(AppKey::Character('a'), true, plain, false);
    let _ = rt.dispatch_desktop_key_input(AppKey::Character('!'), true, shift, false);
    let _ = rt.dispatch_desktop_key_input(AppKey::Space, true, plain, false);
    // Ctrl 修饰、按键释放、控制字符与非可打印命名键均不得补发 Text。
    let _ = rt.dispatch_desktop_key_input(AppKey::Character('a'), true, ctrl, false);
    let _ = rt.dispatch_desktop_key_input(AppKey::Character('a'), false, plain, false);
    let _ = rt.dispatch_desktop_key_input(AppKey::Character('\n'), true, plain, false);
    let _ = rt.dispatch_desktop_key_input(AppKey::Enter, true, plain, false);

    assert_eq!(
        rt.state().events,
        vec![
            "key:Character('a'):true",
            "text:a",
            "key:Character('!'):true",
            "text:!",
            "key:Space:true",
            "text: ",
            "key:Character('a'):true",
            "key:Character('a'):false",
            "key:Character('\\n'):true",
            "key:Enter:true",
        ]
    );

    // 2. 公开的 key_with_repeat_consumed 应如实返回消费标记：普通未拦截键为 false，F12 DevTools 快捷键为 true。
    let (_flags, normal_consumed) =
        rt.key_with_repeat_consumed(AppKey::Character('z'), true, plain, false);
    assert!(!normal_consumed);
    let (_flags, devtools_consumed) =
        rt.key_with_repeat_consumed(AppKey::F(12), true, plain, false);
    assert!(devtools_consumed);
    // 关闭 DevTools 恢复初始态。
    let (_flags, devtools_closed) = rt.key_with_repeat_consumed(AppKey::F(12), true, plain, false);
    assert!(devtools_closed);

    // 3. 聚焦 TextInput 后走双阶段桌面键盘链，每个字符应精确插入一次。
    let input_rect = rt.widget_rect(INPUT_KEY).expect("text input rect");
    let _ = rt.pointer_move(input_rect.center());
    let _ = rt.pointer_down(input_rect.center(), PointerButton::Left);
    let _ = rt.pointer_up(input_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);

    let _ = rt.dispatch_desktop_key_input(AppKey::Character('h'), true, plain, false);
    let _ = rt.dispatch_desktop_key_input(AppKey::Character('i'), true, plain, false);
    let _ = rt.dispatch_desktop_key_input(AppKey::Space, true, plain, false);
    let _ = rt.dispatch_desktop_key_input(AppKey::Character('!'), true, shift, false);
    assert_eq!(
        rt.state_store()
            .get::<TextEditState>(INPUT_KEY)
            .map(TextEditState::text),
        Some("hi !")
    );

    // 4. IME 预编辑活跃时，dispatch_desktop_key_input 不得再向 TextInput 补发 Text。
    let _ = rt.ime(ImeUpdate {
        enabled: true,
        preedit: "ni".into(),
        cursor_range: None,
        commit: None,
        cancelled: false,
    });
    let _ = rt.dispatch_desktop_key_input(AppKey::Character('x'), true, plain, false);
    // `TextEditState::text()` 包含当前预编辑串 `"ni"`，但 `'x'` 不得被补发插入。
    assert_eq!(
        rt.state_store()
            .get::<TextEditState>(INPUT_KEY)
            .map(TextEditState::text),
        Some("hi !ni")
    );
}

#[test]
fn controlled_widget_specs_use_measured_intrinsic_size_for_long_and_cjk_text() {
    use unbound_widgets::alert::{AlertDesc, Severity};
    use unbound_widgets::badge::BadgeDesc;
    use unbound_widgets::button::ButtonDesc;
    use unbound_widgets::checkbox::CheckboxDesc;
    use unbound_widgets::divider::DividerDesc;
    use unbound_widgets::progress::{ProgressDesc, ProgressState};
    use unbound_widgets::slider::SliderDesc;
    use unbound_widgets::switch::SwitchDesc;

    const BTN_SHORT: u64 = 9501;
    const BTN_CJK: u64 = 9502;
    const CHK_CJK: u64 = 9503;
    const SWI_CJK: u64 = 9504;
    const SLD_CJK: u64 = 9505;
    const PRG_ZERO: u64 = 9506;
    const BDG_CJK: u64 = 9507;
    const DIV_CJK: u64 = 9508;
    const ALT_CJK: u64 = 9509;

    #[derive(Default)]
    struct ControlledMeasureApp;

    impl Application for ControlledMeasureApp {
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

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(9500, |ui| {
                ui.row(9510, |row| {
                    row.widget(
                        BTN_SHORT,
                        RawNodeDesc::container(),
                        WidgetSpec::UiWidget(std::sync::Arc::new(ButtonDesc::new(
                            Rect::ZERO,
                            "OK",
                        ))),
                    );
                    row.widget(
                        BTN_CJK,
                        RawNodeDesc::container(),
                        WidgetSpec::UiWidget(std::sync::Arc::new(ButtonDesc::new(
                            Rect::ZERO,
                            "超长中文按钮标签用于验证受控控件真实文本测量防截断回退验证", // lang-ok: CJK layout measurement regression fixture
                        ))),
                    );
                });
                ui.row(9511, |row| {
                    row.widget(
                        CHK_CJK,
                        RawNodeDesc::container(),
                        WidgetSpec::UiWidget(std::sync::Arc::new(CheckboxDesc::new(
                            Rect::ZERO,
                            "启用完整多语言字符宽度实时测量与布局防截断回归校验", // lang-ok: CJK layout measurement regression fixture
                        ))),
                    );
                });
                ui.row(9512, |row| {
                    row.widget(
                        SWI_CJK,
                        RawNodeDesc::container(),
                        WidgetSpec::UiWidget(std::sync::Arc::new(SwitchDesc::new(
                            Rect::ZERO,
                            "开启受控开关长中文标题与状态说明自动宽度扩展", // lang-ok: CJK layout measurement regression fixture
                        ))),
                    );
                });
                ui.row(9513, |row| {
                    row.widget(
                        SLD_CJK,
                        RawNodeDesc::container(),
                        WidgetSpec::UiWidget(std::sync::Arc::new(SliderDesc::new(
                            Rect::ZERO,
                            "长时间运行采样阈值与高精度平滑插值系数调节滑块扩展标签文案", // lang-ok: CJK layout measurement regression fixture
                            0.5,
                            0.0,
                            1.0,
                        ))),
                    );
                });
                ui.row(9514, |row| {
                    row.widget(
                        PRG_ZERO,
                        RawNodeDesc::container(),
                        WidgetSpec::Progress {
                            desc: ProgressDesc::new(Rect::ZERO),
                            state: ProgressState::new(),
                        },
                    );
                });
                ui.row(9517, |row| {
                    row.widget(
                        BDG_CJK,
                        RawNodeDesc::container(),
                        WidgetSpec::Badge(BadgeDesc::new(
                            Rect::ZERO,
                            "已验证受控徽章超长中文文本自动测量防截断", // lang-ok: CJK layout measurement regression fixture
                        )),
                    );
                });
                ui.row(9515, |row| {
                    row.widget(
                        DIV_CJK,
                        RawNodeDesc::container(),
                        WidgetSpec::Divider(
                            DividerDesc::horizontal(Rect::ZERO)
                                .with_label("高级渲染与布局测量分隔标题区域扩展验证文案"), // lang-ok: CJK layout measurement regression fixture
                        ),
                    );
                });
                ui.row(9516, |row| {
                    row.widget(
                        ALT_CJK,
                        RawNodeDesc::container(),
                        WidgetSpec::UiWidget(std::sync::Arc::new(
                            AlertDesc::new(
                                Rect::ZERO,
                                Severity::Warning,
                                "受控提示横幅超长中文标题用于验证固有宽度计算", // lang-ok: CJK layout measurement regression fixture
                            )
                            .with_message(
                                "当提示正文同样较长时，受控 Alert 应通过真实文本测量撑开宽度并保持双行高度。", // lang-ok: CJK layout measurement regression fixture
                            ),
                        )),
                    );
                });
            });
        }
    }

    let mut rt = AppRuntime::new(ControlledMeasureApp, Vec2::new(1200.0, 900.0));
    let _ = rt.frame(0.0);

    let btn_short = rt.widget_rect(BTN_SHORT).expect("short button rect");
    let btn_cjk = rt.widget_rect(BTN_CJK).expect("cjk button rect");
    // 零 rect + 长/CJK 标签应走真实文本测量，显著宽于短按钮且不被视口拉伸。
    assert!(
        btn_cjk.width() > 200.0 && btn_cjk.width() < 1200.0,
        "controlled Button CJK width should use real text measurement, got {}",
        btn_cjk.width()
    );
    assert!(btn_cjk.width() > btn_short.width());

    let chk_cjk = rt.widget_rect(CHK_CJK).expect("cjk checkbox rect");
    assert!(
        chk_cjk.width() > 180.0 && chk_cjk.width() < 1200.0,
        "controlled Checkbox CJK width should exceed 180px, got {}",
        chk_cjk.width()
    );

    let swi_cjk = rt.widget_rect(SWI_CJK).expect("cjk switch rect");
    assert!(
        swi_cjk.width() > 160.0 && swi_cjk.width() < 1200.0,
        "controlled Switch CJK width should exceed hardcoded 48px, got {}",
        swi_cjk.width()
    );

    let sld_cjk = rt.widget_rect(SLD_CJK).expect("cjk slider rect");
    assert!(
        sld_cjk.width() > 160.0 && sld_cjk.width() < 1200.0,
        "controlled Slider CJK width should exceed hardcoded 160px, got {}",
        sld_cjk.width()
    );
    assert!(
        sld_cjk.height() >= unbound_widgets::slider::SLIDER_LABELED_HEIGHT,
        "controlled labeled Slider should reserve labeled height, got {}",
        sld_cjk.height()
    );

    let prg_zero = rt.widget_rect(PRG_ZERO).expect("progress rect");
    assert!(
        (prg_zero.width() - 160.0).abs() < 0.5 && (prg_zero.height() - 12.0).abs() < 0.5,
        "controlled Progress with zero rect should use intrinsic size 160x12, got {:?}",
        prg_zero.size
    );

    let bdg_cjk = rt.widget_rect(BDG_CJK).expect("cjk badge rect");
    assert!(
        bdg_cjk.width() > 120.0 && bdg_cjk.width() < 1200.0,
        "controlled Badge CJK width should exceed hardcoded 22px, got {}",
        bdg_cjk.width()
    );

    let div_cjk = rt.widget_rect(DIV_CJK).expect("cjk divider rect");
    assert!(
        div_cjk.width() > 120.0 && div_cjk.width() < 1200.0,
        "controlled labeled Divider CJK width should exceed hardcoded 1px/64px, got {}",
        div_cjk.width()
    );

    let alt_cjk = rt.widget_rect(ALT_CJK).expect("cjk alert rect");
    assert!(
        alt_cjk.width() > 280.0 && alt_cjk.width() < 1200.0,
        "controlled Alert CJK width should exceed hardcoded 240px, got {}",
        alt_cjk.width()
    );
    assert!(
        alt_cjk.height() >= 64.0,
        "controlled Alert with message should use 64px intrinsic height, got {}",
        alt_cjk.height()
    );
}

#[test]
fn controlled_widget_specs_respect_explicit_rect_and_raw_node_size() {
    use unbound_widgets::badge::BadgeDesc;
    use unbound_widgets::button::ButtonDesc;
    use unbound_widgets::switch::SwitchDesc;

    const EXPLICIT_RECT_BTN: u64 = 9601;
    const EXPLICIT_NODE_SWI: u64 = 9602;
    const EXPLICIT_RECT_BDG: u64 = 9603;

    #[derive(Default)]
    struct ExplicitSizeApp;

    impl Application for ExplicitSizeApp {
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

        fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder) {
            view.column(9600, |ui| {
                ui.widget(
                    EXPLICIT_RECT_BTN,
                    RawNodeDesc::container(),
                    WidgetSpec::UiWidget(std::sync::Arc::new(ButtonDesc::new(
                        Rect::new(0.0, 0.0, 220.0, 40.0),
                        "Go",
                    ))),
                );
                ui.widget(
                    EXPLICIT_NODE_SWI,
                    RawNodeDesc::container().size(260.0, 44.0),
                    WidgetSpec::UiWidget(std::sync::Arc::new(SwitchDesc::new(Rect::ZERO, "Sync"))),
                );
                ui.widget(
                    EXPLICIT_RECT_BDG,
                    RawNodeDesc::container(),
                    WidgetSpec::Badge(BadgeDesc::new(Rect::new(0.0, 0.0, 96.0, 28.0), "New")),
                );
            });
        }
    }

    let mut rt = AppRuntime::new(ExplicitSizeApp, Vec2::new(800.0, 600.0));
    let _ = rt.frame(0.0);

    let btn = rt
        .widget_rect(EXPLICIT_RECT_BTN)
        .expect("explicit rect button");
    assert!((btn.width() - 220.0).abs() < 0.5);
    assert!((btn.height() - 40.0).abs() < 0.5);

    let swi = rt
        .widget_rect(EXPLICIT_NODE_SWI)
        .expect("explicit node switch");
    assert!((swi.width() - 260.0).abs() < 0.5);
    assert!((swi.height() - 44.0).abs() < 0.5);

    let bdg = rt
        .widget_rect(EXPLICIT_RECT_BDG)
        .expect("explicit rect badge");
    assert!((bdg.width() - 96.0).abs() < 0.5);
    assert!((bdg.height() - 28.0).abs() < 0.5);
}

#[test]
fn test_toggle_split_button_primary_dropdown_checked_and_disabled() {
    use unbound_widgets::FluentIcon;

    const TSB_KEY: u64 = 9701;
    const TSB_DISABLED_KEY: u64 = 9702;

    #[derive(Default)]
    struct ToggleSplitTestApp;

    #[derive(Default)]
    struct ToggleSplitTestState {
        checked: bool,
        dispatched: Vec<String>,
        last_hovered: Option<u64>,
    }

    impl Application for ToggleSplitTestApp {
        type State = ToggleSplitTestState;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            ToggleSplitTestState::default()
        }

        fn reduce(
            &mut self,
            state: &mut Self::State,
            event: AppEvent,
            ctx: &mut AppContext,
        ) -> EventOutcome {
            match &event {
                AppEvent::PointerMove { hovered, .. } => {
                    state.last_hovered = *hovered;
                    EventOutcome::new(DirtyFlags::NONE)
                }
                AppEvent::Click { .. } => {
                    if let Some(action) = event.action::<String>(ctx) {
                        if action == "toolbar.filter.toggle" {
                            state.checked = !state.checked;
                        }
                        state.dispatched.push(action);
                        return EventOutcome::new(DirtyFlags::ALL);
                    }
                    EventOutcome::new(DirtyFlags::NONE)
                }
                _ => EventOutcome::new(DirtyFlags::NONE),
            }
        }

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
            view.row(9700, |row| {
                row.toggle_split_button(
                    TSB_KEY,
                    ToggleSplitButtonDesc::label("Filter")
                        .with_icon(FluentIcon::Filter)
                        .with_variant(ButtonVariant::Subtle)
                        .with_min_height(28.0)
                        .with_split_width(28.0)
                        .with_checked(state.checked),
                    "toolbar.filter.toggle",
                    "toolbar.filter.dropdown",
                );
                row.toggle_split_button(
                    TSB_DISABLED_KEY,
                    ToggleSplitButtonDesc::label("Locked")
                        .with_variant(ButtonVariant::Subtle)
                        .with_min_height(28.0)
                        .disabled(true),
                    "toolbar.locked.toggle",
                    "toolbar.locked.dropdown",
                );
            });
        }
    }

    let mut rt = AppRuntime::new(ToggleSplitTestApp, Vec2::new(800.0, 200.0));
    let _ = rt.frame(0.0);

    let full_rect = rt
        .widget_rect(TSB_KEY)
        .expect("ToggleSplitButton should be mounted");
    let main_key = toggle_split_main_node(TSB_KEY);
    let dropdown_key = toggle_split_dropdown_node(TSB_KEY);
    let main_rect = rt
        .widget_rect(main_key)
        .expect("ToggleSplitButton primary sub-hit should be recorded");
    let dropdown_rect = rt
        .widget_rect(dropdown_key)
        .expect("ToggleSplitButton dropdown sub-hit should be recorded");

    assert!((full_rect.height() - 28.0).abs() < 0.5);
    assert!(
        dropdown_rect.width() >= TOGGLE_SPLIT_COMPACT_DROPDOWN_WIDTH,
        "dropdown hotzone must be at least 28dp: {}",
        dropdown_rect.width()
    );
    assert!(
        full_rect.width() > TOGGLE_SPLIT_ICON_SIZE + TOGGLE_SPLIT_ICON_GAP + dropdown_rect.width(),
        "auto layout width must account for icon, gap, text, and dropdown: {}",
        full_rect.width()
    );

    // 1. 悬停主区与下拉区应分别命中独立子热区键
    rt.pointer_move(main_rect.center());
    assert_eq!(rt.state().last_hovered, Some(main_key));
    rt.pointer_move(dropdown_rect.center());
    assert_eq!(rt.state().last_hovered, Some(dropdown_key));

    // 2. 点击左侧主区应派发 primary_action 并切换 checked 态
    rt.pointer_move(main_rect.center());
    let _ = rt.pointer_down(main_rect.center(), PointerButton::Left);
    let _ = rt.pointer_up(main_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.016);
    assert!(rt.state().checked);
    assert_eq!(
        rt.state().dispatched,
        vec!["toolbar.filter.toggle".to_string()]
    );

    // 3. 点击右侧下拉区应派发 dropdown_action 且不反转 checked 态
    rt.pointer_move(dropdown_rect.center());
    let _ = rt.pointer_down(dropdown_rect.center(), PointerButton::Left);
    let _ = rt.pointer_up(dropdown_rect.center(), PointerButton::Left);
    let _ = rt.frame(0.032);
    assert!(rt.state().checked);
    assert_eq!(
        rt.state().dispatched,
        vec![
            "toolbar.filter.toggle".to_string(),
            "toolbar.filter.dropdown".to_string(),
        ]
    );

    // 4. 禁用态下点击主区与下拉区均不派发动作
    let disabled_rect = rt
        .widget_rect(TSB_DISABLED_KEY)
        .expect("disabled ToggleSplitButton should be mounted");
    let disabled_main = Vec2::new(disabled_rect.origin.x + 16.0, disabled_rect.center().y);
    let disabled_drop = Vec2::new(disabled_rect.max().x - 10.0, disabled_rect.center().y);
    rt.pointer_move(disabled_main);
    let _ = rt.pointer_down(disabled_main, PointerButton::Left);
    let _ = rt.pointer_up(disabled_main, PointerButton::Left);
    rt.pointer_move(disabled_drop);
    let _ = rt.pointer_down(disabled_drop, PointerButton::Left);
    let _ = rt.pointer_up(disabled_drop, PointerButton::Left);
    let _ = rt.frame(0.048);

    assert_eq!(
        rt.state().dispatched.len(),
        2,
        "disabled ToggleSplitButton must not dispatch primary or dropdown actions"
    );
}

#[test]
fn row_start_grow_preserves_right_sibling_inside_row_between() {
    const ROOT_K: u64 = 9801;
    const LEFT_SLOT_K: u64 = 9802;
    const RIGHT_BTN_K: u64 = 9803;

    #[derive(Default)]
    struct RowStartGrowApp;

    impl Application for RowStartGrowApp {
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
            ui.container(
                ROOT_K,
                RawNodeDesc::container()
                    .row()
                    .width(Dim::px(420.0))
                    .justify(unbound_abi::Justify::SpaceBetween)
                    .align(unbound_abi::Align::Center)
                    .gap(8.0),
                |bar| {
                    bar.row_start_grow(LEFT_SLOT_K, 6.0, |left| {
                        left.text_primary(9804, "Pending changes require restart", 14.0, 400);
                    });
                    bar.button(RIGHT_BTN_K, ButtonDesc::label("Restart now"));
                },
            );
        }
    }

    let mut rt = AppRuntime::new(RowStartGrowApp, Vec2::new(640.0, 200.0));
    let _ = rt.frame(0.0);

    let root = rt.widget_rect(ROOT_K).expect("root rect");
    let left = rt.widget_rect(LEFT_SLOT_K).expect("left grow slot rect");
    let btn = rt.widget_rect(RIGHT_BTN_K).expect("right button rect");

    assert!(
        btn.max().x <= root.max().x + 0.5,
        "right button must remain inside root bounds: btn={btn:?}, root={root:?}"
    );
    assert!(
        left.max().x <= btn.origin.x + 0.5,
        "row_start_grow must not overlap right sibling: left={left:?}, btn={btn:?}"
    );
}

#[test]
fn text_input_fill_and_number_stepper_fit_narrow_container_without_overlap() {
    const CARD_K: u64 = 9811;
    const FILL_BOX_K: u64 = 9812;
    const FILL_INPUT_K: u64 = 9813;
    const STEPPER_K: u64 = 9814;
    const DEC_K: u64 = 9815;
    const NUM_INPUT_K: u64 = 9816;
    const INC_K: u64 = 9817;

    #[derive(Default)]
    struct NarrowInputApp;

    impl Application for NarrowInputApp {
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
            ui.container(
                CARD_K,
                RawNodeDesc::container()
                    .column()
                    .width(Dim::px(240.0))
                    .padding(unbound_abi::Edges::all(12.0))
                    .gap(8.0),
                |card| {
                    card.container(
                        FILL_BOX_K,
                        RawNodeDesc::container().row().width(Dim::px(96.0)),
                        |box_ui| {
                            box_ui.text_input_fill(
                                FILL_INPUT_K,
                                TextInputDesc::new(Rect::ZERO)
                                    .with_accessible_name("Narrow Fill Input")
                                    .with_placeholder("Very long placeholder text"),
                            );
                        },
                    );
                    card.number_stepper(
                        STEPPER_K,
                        DEC_K,
                        NUM_INPUT_K,
                        INC_K,
                        TextInputDesc::new(Rect::ZERO)
                            .with_accessible_name("Listen Port")
                            .with_value("18420"),
                        84.0,
                        (),
                        (),
                        Some("port"),
                    );
                },
            );
        }
    }

    let mut rt = AppRuntime::new(NarrowInputApp, Vec2::new(400.0, 240.0));
    let _ = rt.frame(0.0);

    let card = rt.widget_rect(CARD_K).expect("card rect");
    let fill_box = rt.widget_rect(FILL_BOX_K).expect("fill box rect");
    let fill_input = rt.widget_rect(FILL_INPUT_K).expect("fill input rect");
    let dec = rt.widget_rect(DEC_K).expect("dec rect");
    let num_input = rt.widget_rect(NUM_INPUT_K).expect("num input rect");
    let inc = rt.widget_rect(INC_K).expect("inc rect");

    assert!(
        fill_input.width() <= fill_box.width() + 0.5 && fill_input.width() < 120.0,
        "text_input_fill must fit narrow 96px box without 160px floor overflow: {fill_input:?}"
    );
    assert!(
        dec.max().x <= num_input.origin.x + 0.5,
        "dec button must not overlap stepper input: dec={dec:?}, input={num_input:?}"
    );
    assert!(
        num_input.max().x <= inc.origin.x + 0.5,
        "stepper input must not overlap inc button: input={num_input:?}, inc={inc:?}"
    );
    assert!(
        inc.max().x <= card.max().x + 0.5,
        "stepper must stay within card right edge: inc={inc:?}, card={card:?}"
    );
}

#[test]
fn select_popup_expands_for_long_options_from_narrow_trigger_and_clamps_to_viewport() {
    const SELECT_K: u64 = 9821;
    const LONG_OPTION: &str = "Export Commented Template from Built-in Preset Configuration";

    #[derive(Default)]
    struct NarrowSelectApp;

    impl Application for NarrowSelectApp {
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
            let mut layout = RawNodeDesc::container().width(Dim::px(56.0));
            layout.flex_shrink = 0.0;
            let desc = unbound_widgets::SelectDesc::new(
                Rect::ZERO,
                vec!["Short".to_owned(), LONG_OPTION.to_owned()],
            );
            ui.add_with_layout(SELECT_K, layout, desc);
        }
    }

    // 1. 常规视口（800px）：56px 触发器打开后弹层应显著宽于 120px 旧下限且完整容纳最长选项。
    let mut rt = AppRuntime::new(NarrowSelectApp, Vec2::new(800.0, 400.0));
    let _ = rt.frame(0.0);
    let trigger = rt
        .widget_rect(SELECT_K)
        .expect("narrow select trigger rect");
    assert!((trigger.width() - 56.0).abs() < 1.0, "trigger={trigger:?}");

    let center = Vec2::new(
        trigger.origin.x + trigger.width() * 0.5,
        trigger.origin.y + trigger.height() * 0.5,
    );
    let _ = rt.dispatch(AppEvent::PointerDown {
        pos: center,
        button: unbound_input::PointerButton::Left,
        target: Some(SELECT_K),
        click_count: 1,
    });
    let _ = rt.frame(0.0);

    let popup_key = unbound_app::select_popup_key(SELECT_K);
    let popup = rt.widget_rect(popup_key).expect("open select popup rect");
    assert!(
        popup.width() > 260.0,
        "popup from 56px trigger must expand beyond 120px to fit long option, got {popup:?}"
    );
    assert!(
        popup.origin.x >= 0.0 && popup.max().x <= 800.0 + 0.5,
        "popup must remain inside viewport bounds: {popup:?}"
    );

    // 2. 极窄视口（320px）：弹层必须钳制在视口安全边界内，不得越出视口。
    let mut narrow_rt = AppRuntime::new(NarrowSelectApp, Vec2::new(320.0, 400.0));
    let _ = narrow_rt.frame(0.0);
    let narrow_trigger = narrow_rt
        .widget_rect(SELECT_K)
        .expect("narrow viewport trigger rect");
    let narrow_center = Vec2::new(
        narrow_trigger.origin.x + narrow_trigger.width() * 0.5,
        narrow_trigger.origin.y + narrow_trigger.height() * 0.5,
    );
    let _ = narrow_rt.dispatch(AppEvent::PointerDown {
        pos: narrow_center,
        button: unbound_input::PointerButton::Left,
        target: Some(SELECT_K),
        click_count: 1,
    });
    let _ = narrow_rt.frame(0.0);

    let clamped_popup = narrow_rt
        .widget_rect(popup_key)
        .expect("clamped select popup rect");
    assert!(
        clamped_popup.origin.x >= 0.0 && clamped_popup.max().x <= 320.0 + 0.5,
        "clamped popup must stay within 320px viewport: {clamped_popup:?}"
    );
}
