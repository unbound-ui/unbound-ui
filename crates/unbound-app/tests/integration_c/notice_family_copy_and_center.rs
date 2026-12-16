//! 统一提示家族（`AlertDesc`、`ToastEntry`、`BannerDesc`、`NoticeEntry`）
//! 垂直居中对齐与默认一键复制全链路无头集成测试。

use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    AlertDesc, BannerDesc, NoticeEntry, Severity, ToastEntry, alert_copy_node, banner_copy_node,
    layout_notice_card, notice_copy_node, toast_copy_node,
};

const ROOT_KEY: u64 = 0x9920_0001;
const ALERT_KEY: u64 = 0x9920_0002;
const ALERT_SINGLE_KEY: u64 = 0x9920_0003;
const TOAST_KEY: u64 = 0x9920_0004;
const BANNER_KEY: u64 = 0x9920_0005;
const STANDARD_NOTICE_KEY: u64 = 0x9920_0006;
const SYSTEM_BANNER_KEY: u64 = 0x9920_0007;
const ALERT_NO_COPY_KEY: u64 = 0x9920_0008;

struct NoticeFamilyApp;

impl Application for NoticeFamilyApp {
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
        view.container(
            ROOT_KEY,
            RawNodeDesc::container()
                .column()
                .gap(8.0)
                .width(Dim::px(520.0))
                .height(Dim::px(560.0)),
            move |root| {
                root.alert(
                    ALERT_KEY,
                    AlertDesc::new(
                        Rect::new(0.0, 0.0, 480.0, 68.0),
                        Severity::Error,
                        "Network timeout",
                    )
                    .with_message("Failed to reach upstream endpoint.")
                    .dismissible(),
                );
                root.alert(
                    ALERT_SINGLE_KEY,
                    AlertDesc::new(
                        Rect::new(0.0, 0.0, 480.0, 48.0),
                        Severity::Info,
                        "All checks passed",
                    ),
                );
                let mut toast = ToastEntry::new(42, "Export complete", Severity::Success)
                    .with_message("Saved report to disk.")
                    .copyable(true);
                toast.y_spring.value = 0.0;
                toast.opacity_spring.value = 1.0;
                root.toast(TOAST_KEY, toast);
                root.banner(
                    BANNER_KEY,
                    BannerDesc::new(
                        Rect::new(0.0, 0.0, 480.0, 44.0),
                        "Hot reload finished",
                        Severity::Info,
                    ),
                );
                root.add(
                    STANDARD_NOTICE_KEY,
                    NoticeEntry::standard_card(
                        301,
                        "Configuration updated",
                        "Restart required to take effect.",
                    )
                    .with_severity(Severity::Warning),
                );
                root.add(
                    SYSTEM_BANNER_KEY,
                    NoticeEntry::system_banner(302, "Build Succeeded", "0 warnings")
                        .with_severity(Severity::Success),
                );
                root.alert(
                    ALERT_NO_COPY_KEY,
                    AlertDesc::new(
                        Rect::new(0.0, 0.0, 480.0, 48.0),
                        Severity::Info,
                        "Non-copyable notice",
                    )
                    .copyable(false),
                );
            },
        );
    }
}

fn click_at(runtime: &mut AppRuntime<NoticeFamilyApp>, target: u64, pos: Vec2) {
    let _ = runtime.dispatch(AppEvent::PointerDown {
        pos,
        button: PointerButton::Left,
        target: Some(target),
        click_count: 1,
    });
    let _ = runtime.dispatch(AppEvent::PointerUp {
        pos,
        button: PointerButton::Left,
        target: Some(target),
    });
}

fn assert_centered(container: Rect, child: Rect, name: &str) {
    let mid_y = container.origin.y + container.height() * 0.5;
    let child_mid_y = child.origin.y + child.height() * 0.5;
    assert!(
        (child_mid_y - mid_y).abs() < 1e-3,
        "{name} center y ({child_mid_y}) must align with container center y ({mid_y})"
    );
}

#[test]
fn unified_notice_family_copies_to_clipboard_and_resets_after_1500ms() {
    let mut runtime = AppRuntime::new(NoticeFamilyApp, Vec2::new(600.0, 640.0));
    let _ = runtime.frame(0.016);

    // 1. AlertDesc（标题 + 正文）
    let alert_rect = runtime.widget_rect(ALERT_KEY).expect("alert laid out");
    let alert_copy = AlertDesc::new(alert_rect, Severity::Error, "Network timeout")
        .with_message("Failed to reach upstream endpoint.")
        .dismissible()
        .copy_rect()
        .expect("alert copy rect");
    click_at(
        &mut runtime,
        alert_copy_node(ALERT_KEY),
        alert_copy.center(),
    );
    assert_eq!(
        runtime.clipboard_get().as_deref(),
        Some("Network timeout\nFailed to reach upstream endpoint.")
    );

    // 2. AlertDesc（单段标题）
    let single_rect = runtime
        .widget_rect(ALERT_SINGLE_KEY)
        .expect("single alert laid out");
    let single_copy = AlertDesc::new(single_rect, Severity::Info, "All checks passed")
        .copy_rect()
        .expect("single alert copy rect");
    click_at(
        &mut runtime,
        alert_copy_node(ALERT_SINGLE_KEY),
        single_copy.center(),
    );
    assert_eq!(
        runtime.clipboard_get().as_deref(),
        Some("All checks passed")
    );

    // 3. ToastEntry（标题 + 正文）
    let toast_rect = runtime.widget_rect(TOAST_KEY).expect("toast laid out");
    let mut toast_probe = ToastEntry::new(42, "Export complete", Severity::Success)
        .with_message("Saved report to disk.")
        .copyable(true);
    toast_probe.y_spring.value = 0.0;
    let toast_copy = toast_probe.copy_rect(toast_rect).expect("toast copy rect");
    click_at(
        &mut runtime,
        toast_copy_node(TOAST_KEY),
        toast_copy.center(),
    );
    assert_eq!(
        runtime.clipboard_get().as_deref(),
        Some("Export complete\nSaved report to disk.")
    );

    // 4. BannerDesc（单段正文）
    let banner_rect = runtime.widget_rect(BANNER_KEY).expect("banner laid out");
    let banner_copy = BannerDesc::new(banner_rect, "Hot reload finished", Severity::Info)
        .copy_rect()
        .expect("banner copy rect");
    click_at(
        &mut runtime,
        banner_copy_node(BANNER_KEY),
        banner_copy.center(),
    );
    assert_eq!(
        runtime.clipboard_get().as_deref(),
        Some("Hot reload finished")
    );

    // 5. NoticeEntry::standard_card（标题 + 正文）
    let std_rect = runtime
        .widget_rect(STANDARD_NOTICE_KEY)
        .expect("standard notice laid out");
    let std_probe = NoticeEntry::standard_card(
        301,
        "Configuration updated",
        "Restart required to take effect.",
    )
    .with_severity(Severity::Warning);
    let std_copy = layout_notice_card(&std_probe, std_rect, false)
        .copy_rect
        .expect("standard notice copy rect");
    click_at(
        &mut runtime,
        notice_copy_node(STANDARD_NOTICE_KEY),
        std_copy.center(),
    );
    assert_eq!(
        runtime.clipboard_get().as_deref(),
        Some("Configuration updated\nRestart required to take effect.")
    );

    // 6. NoticeEntry::system_banner（标题 + 正文）
    let sys_rect = runtime
        .widget_rect(SYSTEM_BANNER_KEY)
        .expect("system banner laid out");
    let sys_probe = NoticeEntry::system_banner(302, "Build Succeeded", "0 warnings")
        .with_severity(Severity::Success);
    let sys_copy = layout_notice_card(&sys_probe, sys_rect, false)
        .copy_rect
        .expect("system banner copy rect");
    click_at(
        &mut runtime,
        notice_copy_node(SYSTEM_BANNER_KEY),
        sys_copy.center(),
    );
    assert_eq!(
        runtime.clipboard_get().as_deref(),
        Some("Build Succeeded\n0 warnings")
    );

    // 7. 禁用 copyable(false) 的提示条不触发剪贴板写入。
    runtime.clipboard_set("sentinel");
    let no_copy_rect = runtime
        .widget_rect(ALERT_NO_COPY_KEY)
        .expect("non-copyable alert laid out");
    click_at(
        &mut runtime,
        ALERT_NO_COPY_KEY,
        Vec2::new(no_copy_rect.max().x - 20.0, no_copy_rect.center().y),
    );
    assert_eq!(runtime.clipboard_get().as_deref(), Some("sentinel"));

    // 8. 推进超过 1500ms 后，所有提示组件的复制反馈态自动回落并请求重绘。
    let dirty = runtime.tick(1.6);
    assert!(
        dirty.contains(DirtyFlags::PAINT),
        "copy feedback reset after 1500ms must mark PAINT dirty"
    );
}

#[test]
fn unified_notice_family_keeps_icons_copy_and_close_aligned() {
    let mut runtime = AppRuntime::new(NoticeFamilyApp, Vec2::new(600.0, 640.0));
    let _ = runtime.frame(0.016);

    let alert_rect = runtime.widget_rect(ALERT_KEY).expect("alert rect");
    let alert = AlertDesc::new(alert_rect, Severity::Error, "Network timeout")
        .with_message("Failed to reach upstream endpoint.")
        .dismissible();
    assert_centered(alert_rect, alert.icon_rect(), "alert icon");
    assert_centered(alert_rect, alert.copy_rect().unwrap(), "alert copy");
    assert_centered(alert_rect, alert.close_rect().unwrap(), "alert close");

    let toast_rect = runtime.widget_rect(TOAST_KEY).expect("toast rect");
    let toast = ToastEntry::new(42, "Export complete", Severity::Success)
        .with_message("Saved report to disk.")
        .copyable(true);
    assert_centered(toast_rect, toast.icon_rect(toast_rect), "toast icon");
    assert_centered(
        toast_rect,
        toast.copy_rect(toast_rect).unwrap(),
        "toast copy",
    );
    assert_centered(toast_rect, toast.close_rect(toast_rect), "toast close");

    let banner_rect = runtime.widget_rect(BANNER_KEY).expect("banner rect");
    let banner = BannerDesc::new(banner_rect, "Hot reload finished", Severity::Info);
    assert_centered(banner_rect, banner.icon_rect(), "banner icon");
    assert_centered(banner_rect, banner.copy_rect().unwrap(), "banner copy");
    assert_centered(banner_rect, banner.close_rect(), "banner close");

    let std_rect = runtime
        .widget_rect(STANDARD_NOTICE_KEY)
        .expect("standard notice rect");
    let std_probe = NoticeEntry::standard_card(
        301,
        "Configuration updated",
        "Restart required to take effect.",
    )
    .with_severity(Severity::Warning);
    let std_layout = layout_notice_card(&std_probe, std_rect, false);
    assert!(std_layout.content_rect.max().x <= std_layout.copy_rect.unwrap().origin.x);
    assert!(std_layout.copy_rect.unwrap().max().x <= std_layout.close_rect.unwrap().origin.x);

    let sys_rect = runtime
        .widget_rect(SYSTEM_BANNER_KEY)
        .expect("system banner rect");
    let sys_probe = NoticeEntry::system_banner(302, "Build Succeeded", "0 warnings")
        .with_severity(Severity::Success);
    let sys_layout = layout_notice_card(&sys_probe, sys_rect, false);
    assert!(sys_layout.content_rect.max().x <= sys_layout.copy_rect.unwrap().origin.x);
    assert!(sys_layout.copy_rect.unwrap().max().x <= sys_layout.close_rect.unwrap().origin.x);
}

#[test]
fn alert_inside_col_stretch_and_settings_card_wraps_without_collapsing_or_overlapping_copy() {
    use unbound_app::testing::HeadlessTestHarness;
    use unbound_gpu::data::PrimType;

    const CARD_KEY: u64 = 0x9920_1001;
    const WRAPPED_ALERT_KEY: u64 = 0x9920_1002;

    let long_cn = "高影响（仅只读扫描来源库，未在源库写入备份）：库级元数据1处包含未识别字段，对应字段未能导入目标库·本次扫描检测到1个未适配字段（累计覆盖1个元数据来源，受影响条目0个）；源库保持原状未被修改，且所有目录索引完整保留。"; // lang-ok: CJK spaceless wrapping fixture

    struct WrappedAlertSettingsApp {
        message: String,
    }

    impl Application for WrappedAlertSettingsApp {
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
            ui.settings_page(0x9920_1000, |page| {
                page.custom_block(0x1920_1010, |block| {
                    block.settings_card(CARD_KEY, |card| {
                        card.custom_row(0x1920_1015, |row| {
                            row.col_stretch(0x9920_1020, 8.0, |col| {
                                col.alert(
                                    WRAPPED_ALERT_KEY,
                                    AlertDesc::message(
                                        Severity::Warning,
                                        "Unrecognized source metadata fields",
                                        self.message.clone(),
                                    )
                                    .copyable(true),
                                );
                            });
                        });
                    });
                });
            });
        }
    }

    let mut harness = HeadlessTestHarness::new(
        WrappedAlertSettingsApp {
            message: long_cn.to_owned(),
        },
        640,
        480,
    );
    let _ = harness.step_frame(0.0);
    harness.assert_layout_invariants();

    let rt = harness.runtime();
    let card_rect = rt
        .widget_rect(CARD_KEY)
        .expect("settings card row laid out");
    let alert_rect = rt
        .widget_rect(WRAPPED_ALERT_KEY)
        .expect("wrapped alert laid out");
    assert!(
        alert_rect.width() > 300.0,
        "alert inside SettingsCard/col_stretch must expand to parent width (> 300px), got {:?}",
        alert_rect
    );
    assert!(
        alert_rect.height() >= 60.0,
        "wrapped multi-line Chinese alert must expand height (>= 60px), got {:?}",
        alert_rect
    );
    assert!(
        alert_rect.max().x <= card_rect.max().x + 0.5,
        "alert right edge ({}) must stay inside card right edge ({})",
        alert_rect.max().x,
        card_rect.max().x
    );

    let probe = AlertDesc::message(
        Severity::Warning,
        "Unrecognized source metadata fields",
        long_cn,
    )
    .copyable(true);
    let mut laid_probe = probe.clone();
    laid_probe.rect = alert_rect;
    let copy_rect = laid_probe.copy_rect().expect("copy button rect");

    let scene = rt.scene();
    let (start, end) = scene
        .node_spans
        .get(&WRAPPED_ALERT_KEY)
        .copied()
        .expect("alert node span emitted");
    let glyph_prims: Vec<_> = scene.primitives[start as usize..end as usize]
        .iter()
        .filter(|p| matches!(p.prim_type(), PrimType::Glyph | PrimType::GlyphColor))
        .collect();
    assert!(
        !glyph_prims.is_empty(),
        "wrapped alert must emit visible glyph primitives"
    );
    // AppRuntime 会将 Copy 按钮自身的 icons 栅格化进同一 node_span 的 Glyph 图元，需排除严格落于 copy_rect 内的按钮图标。
    let text_glyph_prims: Vec<_> = glyph_prims
        .iter()
        .copied()
        .filter(|p| {
            !(p.local_pos[0] >= copy_rect.origin.x - 0.5
                && p.local_pos[0] + p.size[0] <= copy_rect.max().x + 0.5
                && p.local_pos[1] >= copy_rect.origin.y - 0.5
                && p.local_pos[1] + p.size[1] <= copy_rect.max().y + 0.5)
        })
        .collect();
    assert!(
        !text_glyph_prims.is_empty(),
        "wrapped alert must emit visible text glyph primitives"
    );
    let max_text_glyph_x = text_glyph_prims
        .iter()
        .map(|p| p.local_pos[0] + p.size[0])
        .fold(f32::NEG_INFINITY, f32::max);
    let max_glyph_x = glyph_prims
        .iter()
        .map(|p| p.local_pos[0] + p.size[0])
        .fold(f32::NEG_INFINITY, f32::max);
    let max_glyph_y = glyph_prims
        .iter()
        .map(|p| p.local_pos[1] + p.size[1])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        max_text_glyph_x < copy_rect.origin.x,
        "alert text glyphs max_x ({max_text_glyph_x}) must stay strictly left of Copy button ({})",
        copy_rect.origin.x
    );
    assert!(
        max_glyph_x <= card_rect.max().x + 0.5,
        "alert glyphs max_x ({max_glyph_x}) must not overflow card right edge ({})",
        card_rect.max().x
    );
    assert!(
        max_glyph_y <= alert_rect.max().y + 0.5,
        "alert glyphs max_y ({max_glyph_y}) must fit inside alert bottom ({})",
        alert_rect.max().y
    );
}
