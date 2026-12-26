use accesskit::{Action, TreeUpdate};
use unbound_a11y::{A11yAction, A11yNode, Semantics};
use unbound_math::Rect;
use unbound_platform::{A11yBridge, A11yTransport, action_request};

#[derive(Default)]
struct Recorder {
    updates: Vec<TreeUpdate>,
}

impl A11yTransport for Recorder {
    fn send(&mut self, update: TreeUpdate) {
        self.updates.push(update);
    }
}

fn semantics() -> Semantics {
    let mut semantics = Semantics::new(1);
    semantics.upsert(
        50,
        A11yNode::new(
            accesskit::Role::Button,
            "Publish",
            Rect::new(10.0, 10.0, 90.0, 32.0),
        )
        .clickable(),
    );
    semantics.set_focus(50);
    semantics
}

#[test]
fn an_update_reaches_the_transport_only_when_enabled() {
    let mut bridge = A11yBridge::new(Recorder::default());
    let mut tree = semantics();

    assert!(!bridge.publish(&mut tree));
    bridge.set_enabled(true);
    assert!(bridge.publish(&mut tree));
    assert_eq!(bridge.transport_mut().updates.len(), 1);
    assert!(!bridge.publish(&mut tree), "the delta is consumed");
}

#[test]
fn a_platform_click_becomes_an_engine_request() {
    let mut bridge = A11yBridge::new(Recorder::default());
    bridge.set_enabled(true);

    let translated = bridge
        .translate(&action_request(Action::Click, 50, None))
        .expect("click maps to A11yAction::Click");
    assert_eq!(translated.node, 50);
    assert_eq!(translated.action, A11yAction::Click);
    assert_eq!(bridge.requests(), 1);
}

#[test]
fn set_value_carries_the_text_and_unknown_actions_are_dropped() {
    let mut bridge = A11yBridge::new(Recorder::default());
    bridge.set_enabled(true);

    let translated = bridge
        .translate(&action_request(Action::SetValue, 7, Some("hello")))
        .expect("set-value maps");
    assert_eq!(translated.action, A11yAction::SetValue);
    assert_eq!(translated.value.as_deref(), Some("hello"));

    let scroll_left = bridge
        .translate(&action_request(Action::ScrollLeft, 7, None))
        .expect("scroll-left maps");
    assert_eq!(scroll_left.action, A11yAction::ScrollLeft);

    assert!(
        bridge
            .translate(&action_request(Action::ShowTooltip, 7, None))
            .is_none()
    );
}

struct DeafTransport {
    active: bool,
    updates: Vec<TreeUpdate>,
}

impl A11yTransport for DeafTransport {
    fn send(&mut self, update: TreeUpdate) {
        self.updates.push(update);
    }

    fn wants_update(&self) -> bool {
        self.active
    }
}

#[test]
fn a_deaf_transport_leaves_the_semantic_tree_untouched() {
    let mut bridge = A11yBridge::new(DeafTransport {
        active: false,
        updates: Vec::new(),
    });
    bridge.set_enabled(true);
    let mut tree = semantics();

    assert!(!bridge.publish(&mut tree));
    assert_eq!(bridge.transport_mut().updates.len(), 0);

    bridge.transport_mut().active = true;
    assert!(bridge.publish(&mut tree));
    let update = &bridge.transport_mut().updates[0];
    assert!(
        update.tree.is_some(),
        "the first update after activation must carry the full tree"
    );
    assert!(
        update.nodes.iter().any(|(id, _)| id.0 == 50),
        "the full tree must carry every node, not just the changed ones"
    );
}

#[test]
fn frame_diff_and_dpi_export_scale_bounds_and_fill_root_metadata() {
    let mut tree = Semantics::new(1);

    tree.begin_frame(1);
    tree.upsert(
        10,
        A11yNode::new(
            accesskit::Role::Button,
            "Save",
            Rect::new(10.0, 20.0, 100.0, 30.0),
        )
        .clickable(),
    );
    tree.upsert(
        11,
        A11yNode::new(
            accesskit::Role::Slider,
            "Zoom",
            Rect::new(10.0, 60.0, 200.0, 24.0),
        )
        .with_numeric_value(50.0)
        .with_numeric_range(0.0, 100.0, Some(5.0)),
    );
    tree.set_children(1, &[10, 11]);
    tree.end_frame();

    let first = tree
        .take_accessibility_update(2.0, "Editor Window", (800.0, 600.0))
        .expect("first export must emit full tree");
    assert!(first.tree.is_some(), "first export carries Tree metadata");

    let root = first
        .nodes
        .iter()
        .find(|(id, _)| id.0 == 1)
        .map(|(_, node)| node)
        .expect("root window node must exist");
    assert_eq!(root.label(), Some("Editor Window"));
    let root_bounds = root.bounds().expect("root window bounds must be set");
    assert!((root_bounds.x0 - 0.0).abs() < 1e-3);
    assert!((root_bounds.y0 - 0.0).abs() < 1e-3);
    assert!((root_bounds.x1 - 1600.0).abs() < 1e-3);
    assert!((root_bounds.y1 - 1200.0).abs() < 1e-3);

    let btn = first
        .nodes
        .iter()
        .find(|(id, _)| id.0 == 10)
        .map(|(_, node)| node)
        .expect("button node must exist");
    let btn_bounds = btn.bounds().expect("button bounds must be scaled");
    assert!((btn_bounds.x0 - 20.0).abs() < 1e-3);
    assert!((btn_bounds.y0 - 40.0).abs() < 1e-3);
    assert!((btn_bounds.x1 - 220.0).abs() < 1e-3);
    assert!((btn_bounds.y1 - 100.0).abs() < 1e-3);

    tree.begin_frame(1);
    tree.upsert(
        10,
        A11yNode::new(
            accesskit::Role::Button,
            "Save",
            Rect::new(10.0, 20.0, 100.0, 30.0),
        )
        .clickable(),
    );
    tree.upsert(
        11,
        A11yNode::new(
            accesskit::Role::Slider,
            "Zoom",
            Rect::new(10.0, 60.0, 200.0, 24.0),
        )
        .with_numeric_value(50.0)
        .with_numeric_range(0.0, 100.0, Some(5.0)),
    );
    tree.set_children(1, &[10, 11]);
    tree.end_frame();

    assert!(
        tree.take_accessibility_update(2.0, "Editor Window", (800.0, 600.0))
            .is_none(),
        "identical frame must produce zero incremental update"
    );

    tree.begin_frame(1);
    tree.upsert(
        10,
        A11yNode::new(
            accesskit::Role::Button,
            "Save",
            Rect::new(10.0, 20.0, 100.0, 30.0),
        )
        .clickable(),
    );
    tree.set_children(1, &[10]);
    tree.end_frame();

    let delta = tree
        .take_accessibility_update(2.0, "Editor Window", (800.0, 600.0))
        .expect("structural removal must emit incremental update");
    assert!(
        delta.tree.is_none(),
        "subsequent update must be incremental"
    );
    assert!(tree.get(11).is_none(), "unvisited node 11 must be pruned");

    let rescaled = tree
        .take_accessibility_update(1.5, "Editor Window", (800.0, 600.0))
        .expect("scale factor change must re-emit physical bounds");
    let rescaled_btn = rescaled
        .nodes
        .iter()
        .find(|(id, _)| id.0 == 10)
        .map(|(_, node)| node)
        .expect("button must be re-emitted on DPI change");
    let rescaled_bounds = rescaled_btn.bounds().expect("rescaled bounds present");
    assert!((rescaled_bounds.x0 - 15.0).abs() < 1e-3);
    assert!((rescaled_bounds.y0 - 30.0).abs() < 1e-3);
}

#[cfg(windows)]
#[test]
fn win32_subclassing_adapter_attaches_before_show_and_activates_on_wm_getobject() {
    use std::sync::mpsc::channel;

    use unbound_platform::uia_win32::UiaProvider;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SW_SHOWNOACTIVATE, SendMessageW, ShowWindow,
        WINDOW_EX_STYLE, WM_GETOBJECT, WS_OVERLAPPEDWINDOW,
    };
    use windows::core::w;

    // SAFETY: 使用系统内置 STATIC 窗口类创建临时隐藏测试窗口，测试结束前显式销毁。
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("UIA Activation Probe"),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            320,
            240,
            None,
            None,
            None,
            None,
        )
    }
    .expect("CreateWindowExW must succeed for hidden probe window");

    let (tx, _rx) = channel();
    let ak_hwnd = accesskit_windows::HWND(hwnd.0);

    let mut provider = UiaProvider::new(ak_hwnd, tx.clone())
        .expect("UiaProvider::new must succeed before ShowWindow");
    assert!(
        !provider.is_activated(),
        "provider must remain lazy before receiving WM_GETOBJECT"
    );

    const UIA_ROOT_OBJECT_ID: isize = -25;
    // SAFETY: 向当前线程创建的有效测试句柄同步投递 WM_GETOBJECT 探测消息。
    unsafe {
        let _ = SendMessageW(
            hwnd,
            WM_GETOBJECT,
            Some(WPARAM(0)),
            Some(LPARAM(UIA_ROOT_OBJECT_ID)),
        );
    }
    assert!(
        provider.is_activated(),
        "WM_GETOBJECT(UiaRootObjectId) must activate SubclassingAdapter"
    );

    let mut tree = semantics();
    let update = tree
        .take_accessibility_update(1.0, "UIA Activation Probe", (320.0, 240.0))
        .expect("initial tree update must exist");
    provider.update(update);

    // SAFETY: 仅展示临时测试窗口（不抢占焦点），随后即销毁。
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    assert!(
        UiaProvider::new(ak_hwnd, tx).is_none(),
        "UiaProvider::new must reject an already visible window"
    );

    drop(provider);
    // SAFETY: 销毁测试创建的临时原生窗口句柄。
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

#[cfg(windows)]
#[test]
fn win32_uia_provider_tolerates_tree_none_and_repeated_recreation() {
    use std::sync::mpsc::channel;

    use accesskit::{Node, NodeId, Role, TreeId, TreeUpdate};
    use unbound_platform::uia_win32::UiaProvider;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SendMessageW, WINDOW_EX_STYLE, WM_GETOBJECT,
        WS_OVERLAPPEDWINDOW,
    };
    use windows::core::w;

    const UIA_ROOT_OBJECT_ID: isize = -25;

    for round in 0..3_u64 {
        // SAFETY: 使用系统内置 STATIC 类创建隐藏测试窗口并在本轮结束前显式销毁。
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("UIA Recreate Probe"),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                320,
                240,
                None,
                None,
                None,
                None,
            )
        }
        .expect("CreateWindowExW must succeed for hidden probe window");

        let (tx, _rx) = channel();
        let ak_hwnd = accesskit_windows::HWND(hwnd.0);
        let mut provider =
            UiaProvider::new(ak_hwnd, tx).expect("UiaProvider::new must succeed before ShowWindow");

        let mut called_before_activation = false;
        assert!(
            !provider.update_if_active(|| {
                called_before_activation = true;
                None
            }),
            "round {round}: update_if_active must not consume before WM_GETOBJECT"
        );
        assert!(
            !called_before_activation,
            "round {round}: closure must not be evaluated before activation"
        );

        // SAFETY: 向当前线程创建的有效测试句柄同步投递 WM_GETOBJECT。
        unsafe {
            let _ = SendMessageW(
                hwnd,
                WM_GETOBJECT,
                Some(WPARAM(0)),
                Some(LPARAM(UIA_ROOT_OBJECT_ID)),
            );
        }
        assert!(
            provider.is_activated(),
            "round {round}: WM_GETOBJECT must activate UiaProvider"
        );

        let stale_incremental = TreeUpdate {
            nodes: vec![(NodeId(1), Node::new(Role::Window))],
            tree: None,
            tree_id: TreeId::ROOT,
            focus: NodeId(1),
        };
        assert!(provider.update_if_active(|| Some(stale_incremental)));

        assert!(!provider.update_if_active(|| None));

        let mut tree = semantics();
        let full = tree
            .take_accessibility_update(1.0, "UIA Recreate Probe", (320.0, 240.0))
            .expect("initial full tree must exist");
        provider.update(full);

        drop(provider);
        // SAFETY: 销毁本轮创建的临时原生窗口句柄。
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

#[cfg(windows)]
#[test]
fn win32_a11y_publish_with_is_lazy_before_activation_and_tolerates_tree_none() {
    use accesskit::{Node, NodeId, Role, TreeId, TreeUpdate};
    use unbound_platform::Win32A11y;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SendMessageW, WINDOW_EX_STYLE, WM_GETOBJECT,
        WS_OVERLAPPEDWINDOW,
    };
    use windows::core::w;

    const UIA_ROOT_OBJECT_ID: isize = -25;

    // SAFETY: 使用系统内置 STATIC 类创建隐藏测试窗口并在测试结束前显式销毁。
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("Win32A11y Lazy Probe"),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            320,
            240,
            None,
            None,
            None,
            None,
        )
    }
    .expect("CreateWindowExW must succeed for hidden probe window");

    let mut a11y = Win32A11y::new(hwnd.0 as isize);

    let mut called = false;
    assert!(!a11y.publish_with(|| {
        called = true;
        None
    }));
    assert!(!called, "publish_with must be lazy before WM_GETOBJECT");
    assert_eq!(a11y.published(), 0);

    // SAFETY: 向当前线程创建的有效测试句柄同步投递 WM_GETOBJECT。
    unsafe {
        let _ = SendMessageW(
            hwnd,
            WM_GETOBJECT,
            Some(WPARAM(0)),
            Some(LPARAM(UIA_ROOT_OBJECT_ID)),
        );
    }

    assert!(!a11y.publish_with(|| None));
    assert_eq!(a11y.published(), 0);

    let incremental = TreeUpdate {
        nodes: vec![(NodeId(1), Node::new(Role::Window))],
        tree: None,
        tree_id: TreeId::ROOT,
        focus: NodeId(1),
    };
    assert!(a11y.publish_with(|| Some(incremental)));
    assert_eq!(a11y.published(), 1);

    drop(a11y);
    // SAFETY: 销毁测试创建的临时原生窗口句柄。
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}
