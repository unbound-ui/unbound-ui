//! 全提示家族（`AlertDesc`、`ToastEntry`、`BannerDesc`、`CalloutDesc`、`GrowlDesc`）
//! 垂直居中对齐与默认一键复制全链路无头集成测试。

use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
};
use unbound_input::PointerButton;
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    AlertDesc, BannerDesc, CalloutDesc, GrowlDesc, GrowlSeverity, Severity, ToastEntry,
    alert_copy_node, banner_copy_node, callout_copy_node, growl_copy_node, toast_copy_node,
};

const ROOT_KEY: u64 = 0x9920_0001;
const ALERT_KEY: u64 = 0x9920_0002;
const ALERT_SINGLE_KEY: u64 = 0x9920_0003;
const TOAST_KEY: u64 = 0x9920_0004;
const BANNER_KEY: u64 = 0x9920_0005;
const CALLOUT_KEY: u64 = 0x9920_0006;
const GROWL_KEY: u64 = 0x9920_0007;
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
                root.callout(
                    CALLOUT_KEY,
                    CalloutDesc::new(
                        Rect::new(0.0, 0.0, 480.0, 68.0),
                        "Configuration updated",
                        Severity::Warning,
                    )
                    .message("Restart required to take effect."),
                );
                root.growl(
                    GROWL_KEY,
                    GrowlDesc::new(
                        Rect::new(0.0, 0.0, 480.0, 68.0),
                        GrowlSeverity::Success,
                        "Build Succeeded",
                        "0 warnings",
                    ),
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
fn all_five_notice_widgets_copy_to_clipboard_and_reset_after_1500ms() {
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

    // 5. CalloutDesc（标题 + 正文；点击复制按钮不得关闭提示框）
    let callout_rect = runtime.widget_rect(CALLOUT_KEY).expect("callout laid out");
    let callout_copy = CalloutDesc::new(callout_rect, "Configuration updated", Severity::Warning)
        .message("Restart required to take effect.")
        .copy_rect()
        .expect("callout copy rect");
    click_at(
        &mut runtime,
        callout_copy_node(CALLOUT_KEY),
        callout_copy.center(),
    );
    assert_eq!(
        runtime.clipboard_get().as_deref(),
        Some("Configuration updated\nRestart required to take effect.")
    );

    // 6. GrowlDesc（标题 + 正文）
    let growl_rect = runtime.widget_rect(GROWL_KEY).expect("growl laid out");
    let growl_copy = GrowlDesc::new(
        growl_rect,
        GrowlSeverity::Success,
        "Build Succeeded",
        "0 warnings",
    )
    .copy_rect()
    .expect("growl copy rect");
    click_at(
        &mut runtime,
        growl_copy_node(GROWL_KEY),
        growl_copy.center(),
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
fn all_five_notice_widgets_keep_icons_copy_and_close_vertically_centered() {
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

    let callout_rect = runtime.widget_rect(CALLOUT_KEY).expect("callout rect");
    let callout = CalloutDesc::new(callout_rect, "Configuration updated", Severity::Warning)
        .message("Restart required to take effect.");
    assert_centered(callout_rect, callout.icon_rect(), "callout icon");
    assert_centered(callout_rect, callout.copy_rect().unwrap(), "callout copy");
    assert_centered(callout_rect, callout.close_rect().unwrap(), "callout close");

    let growl_rect = runtime.widget_rect(GROWL_KEY).expect("growl rect");
    let growl = GrowlDesc::new(
        growl_rect,
        GrowlSeverity::Success,
        "Build Succeeded",
        "0 warnings",
    );
    assert_centered(growl_rect, growl.icon_rect(), "growl icon");
    assert_centered(growl_rect, growl.copy_rect().unwrap(), "growl copy");
    assert_centered(growl_rect, growl.close_rect(), "growl close");
}
