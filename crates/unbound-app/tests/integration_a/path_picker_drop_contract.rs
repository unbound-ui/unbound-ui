//! `PathPicker` 双阶段 Fluent 拖放区变形、框架级命中收集、严格边缘拒绝与极速 Drop 集成测试（#1792）。

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use unbound_app::prelude::*;
use unbound_app::{Edges, ModalSizePreset, StandardModal};
use unbound_math::Vec2;
use unbound_platform::{
    DropEffect, InboundDragEvent, InboundDragPhase, PlatformDragPayload, PlatformImagePayload,
    PlatformVirtualFileDescriptor,
};
use unbound_widgets::{PathPickerDesc, PathPickerDropRejection};

struct TestTempDir(PathBuf);

impl TestTempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "unbound_pp_drop_{tag}_{}_{}",
            std::process::id(),
            seq
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test temp dir");
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TestTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const KEY_DIR_PICKER: u64 = 1001;
const KEY_FILE_PICKER: u64 = 1002;
const KEY_SAVE_PICKER: u64 = 1003;
const KEY_DISABLED_PICKER: u64 = 1004;
const KEY_READONLY_PICKER: u64 = 1005;
const KEY_NO_DROP_PICKER: u64 = 1006;
const KEY_MODAL_ROOT: u64 = 2001;
const KEY_MODAL_PICKER: u64 = 2002;

#[derive(Default)]
struct DropTestState {
    dir_path: String,
    dir_commits: Vec<String>,
    file_path: String,
    file_commits: Vec<String>,
    save_path: String,
    save_commits: Vec<String>,
    modal_path: String,
    show_modal: bool,
    background_drops: usize,
}

#[derive(Default)]
struct DropTestApp;

impl Application for DropTestApp {
    type State = DropTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        DropTestState {
            dir_path: "/initial/dir".to_owned(),
            file_path: "/initial/file.png".to_owned(),
            save_path: "/initial/out.json".to_owned(),
            ..DropTestState::default()
        }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        if let AppEvent::InboundDragPayload { dropped: true, .. } = event {
            state.background_drops += 1;
        }
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let root_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .padding(Edges::all(16.0))
            .gap(12.0);
        view.container(10, root_desc, |col| {
            // 1. 单行 32px 目录选择器
            col.path_picker_bound_with_commit::<DropTestState>(
                KEY_DIR_PICKER,
                PathPickerDesc::directory(state.dir_path.clone()).with_description("Workspace"),
                |s, v| s.dir_path = v.to_owned(),
                |s, v| s.dir_commits.push(v.to_owned()),
            );

            // 2. 含辅助文本 52px 文件选择器（带扩展名白名单）
            col.path_picker_bound_with_commit::<DropTestState>(
                KEY_FILE_PICKER,
                PathPickerDesc::file(state.file_path.clone())
                    .with_helper_text("Select an image file")
                    .with_accept_extensions([".png", "jpg"]),
                |s, v| s.file_path = v.to_owned(),
                |s, v| s.file_commits.push(v.to_owned()),
            );

            // 3. 保存文件选择器（与 File 一致，仅收单文件拒目录）
            col.path_picker_bound_with_commit::<DropTestState>(
                KEY_SAVE_PICKER,
                PathPickerDesc::save_file(state.save_path.clone()).with_accept_extensions(["json"]),
                |s, v| s.save_path = v.to_owned(),
                |s, v| s.save_commits.push(v.to_owned()),
            );

            // 4. 禁用态、只读态、关闭拖放态（均不得变形或接收投放）
            col.path_picker(
                KEY_DISABLED_PICKER,
                PathPickerDesc::directory("/locked/disabled").with_disabled(true),
            );
            col.path_picker(
                KEY_READONLY_PICKER,
                PathPickerDesc::directory("/locked/readonly").with_read_only(true),
            );
            col.path_picker(
                KEY_NO_DROP_PICKER,
                PathPickerDesc::directory("/locked/nodrop").with_drop_enabled(false),
            );
        });

        if state.show_modal {
            let modal_spec = StandardModal::new(KEY_MODAL_ROOT, ModalSizePreset::Md);
            view.modal(modal_spec, |body| {
                body.path_picker_bound::<DropTestState>(
                    KEY_MODAL_PICKER,
                    PathPickerDesc::directory(state.modal_path.clone()),
                    |s, v| s.modal_path = v.to_owned(),
                );
            });
        }
    }
}

fn wait_probe_done(rt: &AppRuntime<DropTestApp>) {
    let handle = rt.external_drag_probe_handle();
    let start = Instant::now();
    loop {
        if handle.try_snapshot().is_some_and(|s| s.completed) {
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(2), "probe timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn path_picker_two_stage_morph_zero_height_shift_and_disabled_readonly_guard() {
    let tmp = TestTempDir::new("morph_zero_shift");
    let folder = tmp.path().join("TargetFolder");
    std::fs::create_dir(&folder).expect("create folder");

    let mut rt = AppRuntime::new(DropTestApp, Vec2::new(720.0, 600.0));
    let _ = rt.step_logic_frame(0.016);

    // 验证常规态高度：单行 32px，含 helper_text 52px。
    let dir_rect_normal = rt.widget_rect(KEY_DIR_PICKER).expect("dir picker rect");
    let file_rect_normal = rt.widget_rect(KEY_FILE_PICKER).expect("file picker rect");
    assert_eq!(dir_rect_normal.height(), 32.0);
    assert_eq!(file_rect_normal.height(), 52.0);

    // 命中表仅收录可见、非禁用、非只读且启用拖放的 3 个 PathPicker。
    let targets = rt.path_picker_drop_targets();
    let target_keys: Vec<u64> = targets.iter().map(|t| t.root_key).collect();
    assert_eq!(
        target_keys,
        vec![KEY_DIR_PICKER, KEY_FILE_PICKER, KEY_SAVE_PICKER]
    );
    let handle = rt.path_picker_drop_targets_handle();
    assert_eq!(
        handle
            .try_hit_test(dir_rect_normal.center())
            .map(|t| t.root_key),
        Some(KEY_DIR_PICKER)
    );

    // 阶段 1：窗口级 DragEnter（光标在所有 PathPicker 外部），可见可编辑 PathPicker 保持输入框可见并叠加浅主色虚线外框提示。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Hover,
        pos: Some((10.0, 580.0)),
        negotiated_effect: DropEffect::Copy,
        payload: PlatformDragPayload::from_files(vec![folder.clone()]),
        ..InboundDragEvent::default()
    });
    wait_probe_done(&rt);
    let _ = rt.step_logic_frame(0.016);

    assert!(
        rt.widget_rect(PathPickerDesc::drop_hint_key(KEY_DIR_PICKER))
            .is_some(),
        "editable PathPicker must show gentle standby dashed outline on window DragEnter"
    );
    assert!(
        rt.widget_rect(PathPickerDesc::input_key(KEY_DIR_PICKER))
            .is_some(),
        "input must remain visible during Stage 1 standby hint"
    );
    assert!(
        rt.widget_rect(PathPickerDesc::drop_zone_key(KEY_DIR_PICKER))
            .is_none(),
        "drop zone morph must wait until cursor hovers the PathPicker rect"
    );
    assert!(!rt.last_inbound_drag_consumed_by_widget());
    // 禁用/只读/drop_enabled=false 绝不显示提示框也不变形。
    for locked_key in [KEY_DISABLED_PICKER, KEY_READONLY_PICKER, KEY_NO_DROP_PICKER] {
        assert!(
            rt.widget_rect(PathPickerDesc::drop_hint_key(locked_key))
                .is_none(),
            "locked PathPicker {locked_key} must not show standby hint"
        );
        assert!(
            rt.widget_rect(PathPickerDesc::drop_zone_key(locked_key))
                .is_none(),
            "locked PathPicker {locked_key} must not morph"
        );
    }
    // 严格 0x0px 零高度跳动。
    assert_eq!(
        rt.widget_rect(KEY_DIR_PICKER).expect("dir standby rect"),
        dir_rect_normal
    );
    assert_eq!(
        rt.widget_rect(KEY_FILE_PICKER).expect("file standby rect"),
        file_rect_normal
    );

    // 阶段 2a：光标悬停进入 32px 单行目录选择器（匹配目录 -> HoverAccept 原位 DropZone 变形，隐藏输入框）。
    let dir_center = dir_rect_normal.center();
    let (_, consumed) = rt.notify_inbound_drag_event_with_consumption(InboundDragEvent {
        phase: InboundDragPhase::Hover,
        pos: Some((dir_center.x, dir_center.y)),
        negotiated_effect: DropEffect::Copy,
        payload: PlatformDragPayload::from_files(vec![folder.clone()]),
        ..InboundDragEvent::default()
    });
    assert!(
        consumed,
        "hovering active PathPicker must set consumed_by_widget"
    );
    let snap = rt.path_picker_drop_target_snapshot();
    assert_eq!(snap.hovered_target_root, Some(KEY_DIR_PICKER));
    assert_eq!(
        snap.hovered_drop_effect,
        Some(unbound_workspace::DropEffect::Copy)
    );
    assert!(snap.hovered_rejection.is_none());
    assert!(snap.consumed_by_widget);
    let _ = rt.step_logic_frame(0.016);
    let dir_dz_rect = rt
        .widget_rect(PathPickerDesc::drop_zone_key(KEY_DIR_PICKER))
        .expect("hovered PathPicker must morph into in-place DropZone");
    assert_eq!(dir_dz_rect.height(), 32.0);
    assert!(
        rt.widget_rect(PathPickerDesc::input_key(KEY_DIR_PICKER))
            .is_none(),
        "input must be hidden during Stage 2 DropZone morph"
    );
    assert_eq!(
        rt.widget_rect(KEY_DIR_PICKER).expect("dir hover rect"),
        dir_rect_normal
    );

    // 阶段 2b：光标悬停进入 52px 双行文件选择器（拖入目录 -> HoverReject），外盒与 DropZone 均严格保持 52px 零跳动。
    let file_center = file_rect_normal.center();
    let (_, consumed_reject) = rt.notify_inbound_drag_event_with_consumption(InboundDragEvent {
        phase: InboundDragPhase::Hover,
        pos: Some((file_center.x, file_center.y)),
        negotiated_effect: DropEffect::Copy,
        payload: PlatformDragPayload::from_files(vec![folder]),
        ..InboundDragEvent::default()
    });
    assert!(consumed_reject);
    let reject_snap = rt.path_picker_drop_target_snapshot();
    assert_eq!(reject_snap.hovered_target_root, Some(KEY_FILE_PICKER));
    assert_eq!(
        reject_snap.hovered_drop_effect,
        Some(unbound_workspace::DropEffect::None)
    );
    assert_eq!(
        reject_snap.hovered_rejection,
        Some(PathPickerDropRejection::RequiresFile)
    );
    let _ = rt.step_logic_frame(0.016);
    let file_dz_rect = rt
        .widget_rect(PathPickerDesc::drop_zone_key(KEY_FILE_PICKER))
        .expect("52px PathPicker must morph into two-line DropZone");
    assert_eq!(file_dz_rect.height(), 52.0);
    assert_eq!(
        rt.widget_rect(KEY_FILE_PICKER).expect("file reject rect"),
        file_rect_normal
    );

    // DragLeave 立即恢复常规形态。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent::leave());
    let _ = rt.step_logic_frame(0.016);
    assert!(
        rt.widget_rect(PathPickerDesc::drop_zone_key(KEY_DIR_PICKER))
            .is_none()
    );
    assert!(
        rt.widget_rect(PathPickerDesc::input_key(KEY_DIR_PICKER))
            .is_some()
    );
    assert_eq!(
        rt.widget_rect(KEY_DIR_PICKER).expect("dir restored rect"),
        dir_rect_normal
    );
}

#[test]
fn path_picker_drop_enforces_strict_edge_semantics_and_auto_commits() {
    let tmp = TestTempDir::new("edge_semantics");
    let folder = tmp.path().join("Assets");
    let png_file = tmp.path().join("hero.png");
    let txt_file = tmp.path().join("notes.txt");
    let json_file = tmp.path().join("config.json");
    std::fs::create_dir(&folder).expect("create folder");
    std::fs::write(&png_file, b"png").expect("write png");
    std::fs::write(&txt_file, b"txt").expect("write txt");
    std::fs::write(&json_file, b"{}").expect("write json");

    let mut rt = AppRuntime::new(DropTestApp, Vec2::new(720.0, 600.0));
    let _ = rt.step_logic_frame(0.016);

    let dir_pos = rt.widget_rect(KEY_DIR_PICKER).unwrap().center();
    let file_pos = rt.widget_rect(KEY_FILE_PICKER).unwrap().center();
    let save_pos = rt.widget_rect(KEY_SAVE_PICKER).unwrap().center();

    // 1. 多选拖入严格拒绝（不静默截断）。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Drop,
        pos: Some((file_pos.x, file_pos.y)),
        payload: PlatformDragPayload::from_files(vec![png_file.clone(), txt_file.clone()]),
        ..InboundDragEvent::default()
    });
    assert!(matches!(
        rt.take_last_path_picker_drop_outcome(),
        Some(PathPickerDropOutcome::Rejected {
            root_key: KEY_FILE_PICKER,
            reason: PathPickerDropRejection::MultipleItems,
            ..
        })
    ));
    assert_eq!(rt.state().file_path, "/initial/file.png");

    // 2. 非本地载荷（虚拟文件、文本、URL、图片）全部拒绝。
    let mut vf = PlatformDragPayload::default();
    vf.virtual_files.push(PlatformVirtualFileDescriptor {
        file_name: "cloud.png".to_owned(),
        is_directory: false,
        file_size: Some(10),
        mime: None,
    });
    let img = PlatformDragPayload {
        image: Some(PlatformImagePayload {
            width: 16,
            height: 16,
            mime: "image/png".to_owned(),
            bytes: vec![0; 4],
        }),
        ..Default::default()
    };
    for payload in [
        vf,
        PlatformDragPayload::from_text("/tmp/fake.png"),
        PlatformDragPayload::from_url("https://example.com/a.png"),
        img,
    ] {
        let _ = rt.notify_inbound_drag_event(InboundDragEvent {
            phase: InboundDragPhase::Drop,
            pos: Some((file_pos.x, file_pos.y)),
            payload,
            ..InboundDragEvent::default()
        });
        assert!(matches!(
            rt.take_last_path_picker_drop_outcome(),
            Some(PathPickerDropOutcome::Rejected {
                root_key: KEY_FILE_PICKER,
                reason: PathPickerDropRejection::NonLocalPayload,
                ..
            })
        ));
    }

    // 3. 类型不匹配：向 Directory 拖入文件 -> 拒绝（不隐式取父目录）。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Hover,
        pos: Some((dir_pos.x, dir_pos.y)),
        payload: PlatformDragPayload::from_files(vec![png_file.clone()]),
        ..InboundDragEvent::default()
    });
    wait_probe_done(&rt);
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Drop,
        pos: Some((dir_pos.x, dir_pos.y)),
        payload: PlatformDragPayload::from_files(vec![png_file.clone()]),
        ..InboundDragEvent::default()
    });
    assert!(matches!(
        rt.take_last_path_picker_drop_outcome(),
        Some(PathPickerDropOutcome::Rejected {
            root_key: KEY_DIR_PICKER,
            reason: PathPickerDropRejection::RequiresDirectory,
            ..
        })
    ));
    assert_eq!(rt.state().dir_path, "/initial/dir");

    // 4. 扩展名不匹配：向 File([png, jpg]) 拖入 .txt -> 拒绝。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Hover,
        pos: Some((file_pos.x, file_pos.y)),
        payload: PlatformDragPayload::from_files(vec![txt_file.clone()]),
        ..InboundDragEvent::default()
    });
    wait_probe_done(&rt);
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Drop,
        pos: Some((file_pos.x, file_pos.y)),
        payload: PlatformDragPayload::from_files(vec![txt_file]),
        ..InboundDragEvent::default()
    });
    assert!(matches!(
        rt.take_last_path_picker_drop_outcome(),
        Some(PathPickerDropOutcome::Rejected {
            root_key: KEY_FILE_PICKER,
            reason: PathPickerDropRejection::UnsupportedExtension(_),
            ..
        })
    ));
    assert_eq!(rt.state().file_path, "/initial/file.png");

    // 5. SaveFile 拒绝目录、接受单文件（匹配 .json）并自动走 on_change + on_commit。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Hover,
        pos: Some((save_pos.x, save_pos.y)),
        payload: PlatformDragPayload::from_files(vec![folder.clone()]),
        ..InboundDragEvent::default()
    });
    wait_probe_done(&rt);
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Drop,
        pos: Some((save_pos.x, save_pos.y)),
        payload: PlatformDragPayload::from_files(vec![folder.clone()]),
        ..InboundDragEvent::default()
    });
    assert!(matches!(
        rt.take_last_path_picker_drop_outcome(),
        Some(PathPickerDropOutcome::Rejected {
            root_key: KEY_SAVE_PICKER,
            reason: PathPickerDropRejection::RequiresFile,
            ..
        })
    ));
    assert_eq!(rt.state().save_path, "/initial/out.json");

    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Hover,
        pos: Some((save_pos.x, save_pos.y)),
        payload: PlatformDragPayload::from_files(vec![json_file.clone()]),
        ..InboundDragEvent::default()
    });
    wait_probe_done(&rt);
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Drop,
        pos: Some((save_pos.x, save_pos.y)),
        payload: PlatformDragPayload::from_files(vec![json_file.clone()]),
        ..InboundDragEvent::default()
    });
    let expected_json = json_file.to_string_lossy().into_owned();
    assert_eq!(rt.state().save_path, expected_json);
    assert_eq!(rt.state().save_commits, vec![expected_json]);

    // 6. 合法目录拖入 Directory -> 自动回填且触发 on_change + on_commit，且不泄漏到后台视图。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Hover,
        pos: Some((dir_pos.x, dir_pos.y)),
        payload: PlatformDragPayload::from_files(vec![folder.clone()]),
        ..InboundDragEvent::default()
    });
    wait_probe_done(&rt);
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Drop,
        pos: Some((dir_pos.x, dir_pos.y)),
        payload: PlatformDragPayload::from_files(vec![folder.clone()]),
        ..InboundDragEvent::default()
    });
    let expected_dir = folder.to_string_lossy().into_owned();
    assert_eq!(rt.state().dir_path, expected_dir);
    assert_eq!(rt.state().dir_commits, vec![expected_dir]);
    assert_eq!(
        rt.state().background_drops,
        0,
        "PathPicker-handled drops must not leak to background handlers"
    );
}

#[test]
fn fast_drop_without_prior_hover_waits_for_async_probe_and_commits_on_main_loop() {
    let tmp = TestTempDir::new("fast_drop");
    let folder = tmp.path().join("FastDropDir");
    let file = tmp.path().join("wrong.txt");
    std::fs::create_dir(&folder).expect("create folder");
    std::fs::write(&file, b"hello").expect("write file");

    let mut rt = AppRuntime::new(DropTestApp, Vec2::new(720.0, 600.0));
    let wake_hits = Arc::new(AtomicUsize::new(0));
    let wake_hits_cloned = Arc::clone(&wake_hits);
    let wake = WakeHandle::new();
    wake.set(Arc::new(move || {
        wake_hits_cloned.fetch_add(1, Ordering::AcqRel);
    }));
    rt.set_external_drag_wake_handle(wake);
    let _ = rt.step_logic_frame(0.016);

    let dir_pos = rt.widget_rect(KEY_DIR_PICKER).unwrap().center();

    // 极速直落合法目录（无预先悬停，主线程严禁同步读盘）。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Drop,
        pos: Some((dir_pos.x, dir_pos.y)),
        payload: PlatformDragPayload::from_files(vec![folder.clone()]),
        ..InboundDragEvent::default()
    });
    let start = Instant::now();
    let expected_dir = folder.to_string_lossy().into_owned();
    loop {
        let _ = rt.poll_async();
        if rt.state().dir_path == expected_dir {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "fast drop deferred commit timed out"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(wake_hits.load(Ordering::Acquire) >= 1);
    assert_eq!(rt.state().dir_commits, vec![expected_dir.clone()]);

    // 极速直落非法文件到 Directory -> 异步校验后拒绝且不修改原值。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Drop,
        pos: Some((dir_pos.x, dir_pos.y)),
        payload: PlatformDragPayload::from_files(vec![file]),
        ..InboundDragEvent::default()
    });
    let start = Instant::now();
    loop {
        let _ = rt.poll_async();
        if matches!(
            rt.last_path_picker_drop_outcome(),
            Some(PathPickerDropOutcome::Rejected {
                root_key: KEY_DIR_PICKER,
                reason: PathPickerDropRejection::RequiresDirectory,
                ..
            })
        ) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "fast drop deferred rejection timed out"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(rt.state().dir_path, expected_dir);
}

#[test]
fn modal_overlay_blocks_underlying_flow_path_pickers_from_hit_testing() {
    let mut rt = AppRuntime::new(DropTestApp, Vec2::new(720.0, 600.0));
    rt.state_mut().show_modal = true;
    let _ = rt.step_logic_frame(0.016);

    let targets = rt.path_picker_drop_targets();
    let flow_dir = targets
        .iter()
        .find(|t| t.root_key == KEY_DIR_PICKER)
        .expect("flow dir picker collected");
    assert!(
        flow_dir.blocked_by_modal,
        "flow PathPicker under active modal must be marked blocked_by_modal"
    );
    assert_eq!(flow_dir.overlay_layer, PathPickerOverlayLayer::Flow);

    let modal_picker = targets
        .iter()
        .find(|t| t.root_key == KEY_MODAL_PICKER)
        .expect("modal PathPicker collected");
    assert!(!modal_picker.blocked_by_modal);
    assert!(matches!(
        modal_picker.overlay_layer,
        PathPickerOverlayLayer::Modal { .. }
    ));

    // 命中测试在底层 flow PathPicker 上返回 None，在模态内 PathPicker 上返回模态目标。
    assert!(
        rt.hit_test_path_picker_drop_target(flow_dir.rect.center())
            .is_none()
    );
    assert_eq!(
        rt.hit_test_path_picker_drop_target(modal_picker.rect.center())
            .map(|t| t.root_key),
        Some(KEY_MODAL_PICKER)
    );
}

#[test]
fn escape_and_window_focus_loss_immediately_reset_drop_zone_and_snapshot() {
    let tmp = TestTempDir::new("escape_and_blur");
    let folder = tmp.path().join("ResetFolder");
    std::fs::create_dir(&folder).expect("create folder");

    let mut rt = AppRuntime::new(DropTestApp, Vec2::new(720.0, 600.0));
    let _ = rt.step_logic_frame(0.016);
    let dir_center = rt.widget_rect(KEY_DIR_PICKER).unwrap().center();

    // 1. 悬停进入 DropZone 形态后按下 Esc，立即复位为普通输入框并清理快照。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Hover,
        pos: Some((dir_center.x, dir_center.y)),
        negotiated_effect: DropEffect::Copy,
        payload: PlatformDragPayload::from_files(vec![folder.clone()]),
        ..InboundDragEvent::default()
    });
    wait_probe_done(&rt);
    let _ = rt.step_logic_frame(0.016);
    assert!(
        rt.widget_rect(PathPickerDesc::drop_zone_key(KEY_DIR_PICKER))
            .is_some()
    );

    let (_, esc_consumed) =
        rt.key_with_repeat_consumed(AppKey::Escape, true, Modifiers::default(), false);
    assert!(esc_consumed, "Esc must cancel active external drag session");
    let _ = rt.step_logic_frame(0.016);
    assert!(
        rt.widget_rect(PathPickerDesc::drop_zone_key(KEY_DIR_PICKER))
            .is_none()
    );
    assert!(
        rt.widget_rect(PathPickerDesc::input_key(KEY_DIR_PICKER))
            .is_some()
    );
    assert!(!rt.last_inbound_drag_consumed_by_widget());
    assert_eq!(
        rt.path_picker_drop_target_snapshot().hovered_target_root,
        None
    );

    // 2. 再次悬停进入 DropZone 形态后触发窗口失焦，立即复位为普通输入框。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Hover,
        pos: Some((dir_center.x, dir_center.y)),
        negotiated_effect: DropEffect::Copy,
        payload: PlatformDragPayload::from_files(vec![folder]),
        ..InboundDragEvent::default()
    });
    wait_probe_done(&rt);
    let _ = rt.step_logic_frame(0.016);
    assert!(
        rt.widget_rect(PathPickerDesc::drop_zone_key(KEY_DIR_PICKER))
            .is_some()
    );

    let _ = rt.set_window_focused(false);
    let _ = rt.step_logic_frame(0.016);
    assert!(
        rt.widget_rect(PathPickerDesc::drop_zone_key(KEY_DIR_PICKER))
            .is_none()
    );
    assert!(
        rt.widget_rect(PathPickerDesc::input_key(KEY_DIR_PICKER))
            .is_some()
    );
    assert!(!rt.last_inbound_drag_consumed_by_widget());
}

#[test]
fn scrolled_out_path_picker_is_culled_by_clipped_rect_and_not_hit() {
    const KEY_SCROLL: u64 = 9001;
    const KEY_OFFSCREEN_PICKER: u64 = 9002;

    #[derive(Default)]
    struct ScrollDropApp;

    impl Application for ScrollDropApp {
        type State = String;

        fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
            "/initial".to_owned()
        }

        fn reduce(
            &mut self,
            _state: &mut Self::State,
            _event: AppEvent,
            _ctx: &mut AppContext,
        ) -> EventOutcome {
            EventOutcome::default()
        }

        fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
            let root = RawNodeDesc::container()
                .column()
                .width(Dim::px(400.0))
                .height(Dim::px(120.0));
            view.container(9000, root, |col| {
                col.scroll_view(KEY_SCROLL, ScrollViewConfig::vertical(), |scroll| {
                    // 顶部占位把 PathPicker 推到滚动视口之外（y = 300..332 > 100）。
                    let spacer = RawNodeDesc::container()
                        .width(Dim::px(360.0))
                        .height(Dim::px(300.0));
                    scroll.container(9003, spacer, |_| {});
                    scroll.path_picker(
                        KEY_OFFSCREEN_PICKER,
                        PathPickerDesc::directory(state.clone()),
                    );
                });
            });
        }
    }

    let mut rt = AppRuntime::new(ScrollDropApp, Vec2::new(600.0, 500.0));
    let _ = rt.step_logic_frame(0.016);

    assert!(
        rt.path_picker_drop_targets()
            .iter()
            .all(|t| t.root_key != KEY_OFFSCREEN_PICKER),
        "PathPicker clipped outside ScrollableArea viewport must not be collected as drop target"
    );
    assert!(
        rt.hit_test_path_picker_drop_target(Vec2::new(100.0, 316.0))
            .is_none()
    );
}

#[test]
fn runtime_locale_auto_injects_five_language_path_picker_drop_labels() {
    let mut rt = AppRuntime::new(DropTestApp, Vec2::new(720.0, 600.0));
    let mut seen_release_labels = std::collections::HashSet::new();
    for locale in [
        Locale::EnUs,
        Locale::ZhCn,
        Locale::ZhTw,
        Locale::JaJp,
        Locale::KoKr,
    ] {
        rt.set_locale(locale.tag());
        let _ = rt.step_logic_frame(0.016);
        let dir_target = rt
            .path_picker_drop_targets()
            .iter()
            .find(|t| t.root_key == KEY_DIR_PICKER)
            .expect("dir target present");
        let expected = unbound_app::path_picker_labels(locale);
        assert_eq!(dir_target.labels, expected);
        assert!(!dir_target.labels.drop_standby_directory.is_empty());
        assert!(!dir_target.labels.drop_release_directory.is_empty());
        assert!(!dir_target.labels.drop_reject_multiple_directory.is_empty());
        seen_release_labels.insert(dir_target.labels.drop_release_directory.clone());
    }
    assert_eq!(seen_release_labels.len(), 5);
}

// ============================================================================
// #2146：全局拖拽语义引导态（PathPicker + FileDrop）与应用内投放 ADR-0140 闭环
// ============================================================================

const KEY_FD_MULTI: u64 = 3001;
const KEY_FD_SINGLE: u64 = 3002;
const KEY_FD_DISABLED: u64 = 3003;

#[derive(Default)]
struct SemanticGuidanceApp;

impl Application for SemanticGuidanceApp {
    type State = DropTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        DropTestState {
            dir_path: "/initial/dir".to_owned(),
            file_path: "/initial/file.png".to_owned(),
            save_path: "/initial/out.json".to_owned(),
            ..DropTestState::default()
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        let root_desc = RawNodeDesc::container()
            .column()
            .width(Dim::percent(100.0))
            .height(Dim::percent(100.0))
            .padding(Edges::all(16.0))
            .gap(10.0);
        view.container(3000, root_desc, |col| {
            col.path_picker_bound_with_commit::<DropTestState>(
                KEY_DIR_PICKER,
                PathPickerDesc::directory(state.dir_path.clone()),
                |s, v| s.dir_path = v.to_owned(),
                |s, v| s.dir_commits.push(v.to_owned()),
            );
            col.path_picker_bound_with_commit::<DropTestState>(
                KEY_FILE_PICKER,
                PathPickerDesc::file(state.file_path.clone())
                    .with_helper_text("Select an image")
                    .with_accept_extensions([".png", "jpg"]),
                |s, v| s.file_path = v.to_owned(),
                |s, v| s.file_commits.push(v.to_owned()),
            );
            let mut multi_fd =
                unbound_widgets::FileDropDesc::new(unbound_math::Rect::new(0.0, 0.0, 260.0, 72.0));
            multi_fd.hint = "Drop files".to_owned();
            multi_fd.accept_multiple = true;
            col.file_drop(KEY_FD_MULTI, multi_fd);

            let mut single_fd =
                unbound_widgets::FileDropDesc::new(unbound_math::Rect::new(0.0, 0.0, 260.0, 72.0));
            single_fd.hint = "Drop single file".to_owned();
            single_fd.accept_multiple = false;
            col.file_drop(KEY_FD_SINGLE, single_fd);

            let mut disabled_fd =
                unbound_widgets::FileDropDesc::new(unbound_math::Rect::new(0.0, 0.0, 260.0, 72.0));
            disabled_fd.hint = "Disabled drop".to_owned();
            disabled_fd.disabled = true;
            col.file_drop(KEY_FD_DISABLED, disabled_fd);
        });

        if state.show_modal {
            let modal_spec = StandardModal::new(KEY_MODAL_ROOT, ModalSizePreset::Md);
            view.modal(modal_spec, |body| {
                body.path_picker_bound::<DropTestState>(
                    KEY_MODAL_PICKER,
                    PathPickerDesc::directory(state.modal_path.clone()),
                    |s, v| s.modal_path = v.to_owned(),
                );
            });
        }
    }
}

#[test]
fn path_picker_and_file_drop_prefilter_standby_by_payload_and_isolate_non_data_drags() {
    use unbound_workspace::{
        ActiveDragKind, DragGuardPhase, DragPathEntry, DragPayloadSummary, NodeId, SlotId, WindowId,
    };

    let mut rt = AppRuntime::new(SemanticGuidanceApp, Vec2::new(720.0, 680.0));
    let _ = rt.step_logic_frame(0.016);

    let dir_rect = rt.widget_rect(KEY_DIR_PICKER).expect("dir picker rect");
    let file_rect = rt.widget_rect(KEY_FILE_PICKER).expect("file picker rect");

    // 1. 单目录起拖（仍处 Arming 态即应立即亮起）：Directory PathPicker 与通用 FileDrop 亮 Standby；
    //    File([png, jpg]) PathPicker 与禁用 FileDrop 保持静默 Normal。
    let _ = rt.pointer_move(Vec2::new(10.0, 650.0));
    rt.begin_data_drag(DragPayloadSummary::from_directory("/workspace/assets"))
        .expect("begin dir data drag");
    let _ = rt.pointer_move(Vec2::new(26.0, 650.0));
    let _ = rt.step_logic_frame(0.016);

    assert_eq!(
        rt.global_drag_state().guard_phase,
        DragGuardPhase::Arming,
        "drag should still be in Arming phase on first frame"
    );
    assert!(
        rt.widget_rect(PathPickerDesc::drop_hint_key(KEY_DIR_PICKER))
            .is_some(),
        "compatible Directory PathPicker must enter Standby immediately in Arming"
    );
    assert!(
        rt.widget_rect(PathPickerDesc::drop_hint_key(KEY_FILE_PICKER))
            .is_none(),
        "incompatible File PathPicker must stay silent Normal in Stage 1"
    );
    assert!(
        rt.file_drop_state(KEY_FD_MULTI)
            .is_some_and(|s| s.is_standby()),
        "generic multi FileDrop must light up Standby on directory drag"
    );
    assert!(
        rt.file_drop_state(KEY_FD_SINGLE)
            .is_some_and(|s| s.is_standby()),
        "single FileDrop must light up Standby on single-item drag"
    );
    assert!(
        rt.file_drop_state(KEY_FD_DISABLED)
            .is_some_and(|s| !s.is_standby()),
        "disabled FileDrop must stay silent"
    );
    assert_eq!(rt.widget_rect(KEY_DIR_PICKER).unwrap(), dir_rect);
    assert_eq!(rt.widget_rect(KEY_FILE_PICKER).unwrap(), file_rect);

    // 悬停到不兼容的 File PathPicker 上时切入 HoverReject 告知具体拒收原因，且保持 0x0px 零高度跳动。
    let _ = rt.pointer_move(file_rect.center());
    let _ = rt.step_logic_frame(0.016);
    assert!(
        rt.widget_rect(PathPickerDesc::drop_zone_key(KEY_FILE_PICKER))
            .is_some(),
        "hovering incompatible PathPicker must show HoverReject DropZone"
    );
    assert_eq!(
        rt.path_picker_drop_target_snapshot().hovered_rejection,
        Some(PathPickerDropRejection::RequiresFile)
    );
    assert_eq!(rt.widget_rect(KEY_FILE_PICKER).unwrap(), file_rect);

    rt.cancel_data_drag();
    let _ = rt.step_logic_frame(0.016);

    // 2. 多选 .png 文件拖拽：所有 PathPicker 静默 Normal；multi FileDrop 亮 Standby；single FileDrop 静默。
    let multi_png = DragPayloadSummary::from_files([
        DragPathEntry::file("/tmp/a.png"),
        DragPathEntry::file("/tmp/b.png"),
    ]);
    let _ = rt.pointer_move(Vec2::new(10.0, 650.0));
    rt.begin_data_drag(multi_png).expect("begin multi png drag");
    let _ = rt.pointer_move(Vec2::new(26.0, 650.0));
    let _ = rt.step_logic_frame(0.016);
    assert!(
        rt.widget_rect(PathPickerDesc::drop_hint_key(KEY_DIR_PICKER))
            .is_none()
    );
    assert!(
        rt.widget_rect(PathPickerDesc::drop_hint_key(KEY_FILE_PICKER))
            .is_none()
    );
    assert!(
        rt.file_drop_state(KEY_FD_MULTI)
            .is_some_and(|s| s.is_standby())
    );
    assert!(
        rt.file_drop_state(KEY_FD_SINGLE)
            .is_some_and(|s| !s.is_standby())
    );
    rt.cancel_data_drag();
    let _ = rt.step_logic_frame(0.016);

    // 3. 非文件载荷（自定义命名空间）：所有 PathPicker 与 FileDrop 一律静默。
    let _ = rt.pointer_move(Vec2::new(10.0, 650.0));
    rt.begin_data_drag(DragPayloadSummary::new().with_custom_namespace("app.asset/tag"))
        .expect("begin custom drag");
    let _ = rt.pointer_move(Vec2::new(26.0, 650.0));
    let _ = rt.step_logic_frame(0.016);
    assert!(
        rt.widget_rect(PathPickerDesc::drop_hint_key(KEY_DIR_PICKER))
            .is_none()
    );
    assert!(
        rt.widget_rect(PathPickerDesc::drop_hint_key(KEY_FILE_PICKER))
            .is_none()
    );
    assert!(
        rt.file_drop_state(KEY_FD_MULTI)
            .is_some_and(|s| !s.is_standby())
    );
    assert!(
        rt.file_drop_state(KEY_FD_SINGLE)
            .is_some_and(|s| !s.is_standby())
    );
    rt.cancel_data_drag();
    let _ = rt.step_logic_frame(0.016);

    // 4. 非 DataDrag 隔离矩阵：TabDrag / WindowDrag / SplitResizeDrag / MarqueeSelect / ItemReorder
    //    期间所有数据投放区绝对静默，且不叠加外部拖拽 HUD。
    for kind in [
        ActiveDragKind::TabDrag {
            source_window: WindowId::new(0),
            slot_id: SlotId::new(1),
            duplicate: false,
        },
        ActiveDragKind::WindowDrag {
            source_window: WindowId::new(0),
            dockable: true,
        },
        ActiveDragKind::SplitResizeDrag {
            window_id: WindowId::new(0),
            split_id: NodeId::new(1),
            divider_index: 0,
        },
        ActiveDragKind::MarqueeSelect {
            window_id: WindowId::new(0),
            region_id: 1,
        },
        ActiveDragKind::ItemReorder {
            window_id: WindowId::new(0),
            list_id: 1,
            item_id: 2,
        },
    ] {
        match kind {
            ActiveDragKind::MarqueeSelect { region_id, .. } => {
                rt.begin_marquee_select(region_id)
                    .expect("begin marquee select");
            }
            ActiveDragKind::ItemReorder {
                list_id, item_id, ..
            } => {
                rt.begin_item_reorder(list_id, item_id)
                    .expect("begin item reorder");
            }
            other => {
                rt.begin_workspace_drag(other)
                    .expect("begin workspace drag");
            }
        }
        let _ = rt.step_logic_frame(0.016);
        assert!(
            rt.widget_rect(PathPickerDesc::drop_hint_key(KEY_DIR_PICKER))
                .is_none(),
            "PathPicker must remain silent during {kind:?}"
        );
        assert!(
            rt.widget_rect(PathPickerDesc::drop_hint_key(KEY_FILE_PICKER))
                .is_none(),
            "File PathPicker must remain silent during {kind:?}"
        );
        assert!(
            rt.file_drop_state(KEY_FD_MULTI)
                .is_some_and(|s| !s.is_standby()),
            "FileDrop must remain silent during {kind:?}"
        );
        // 即使期间意外收到外部拖入事件，也不得叠加外部拖拽 HUD。
        let _ = rt.notify_inbound_drag_event(InboundDragEvent {
            phase: InboundDragPhase::Hover,
            pos: Some((10.0, 650.0)),
            negotiated_effect: DropEffect::Copy,
            payload: PlatformDragPayload::from_files(vec![PathBuf::from("/tmp/x.png")]),
            ..InboundDragEvent::default()
        });
        assert!(
            rt.active_managed_external_drag_hud_spec().is_none(),
            "external drag HUD must not overlay during {kind:?}"
        );
        // 提权悬停事件同样必须被 drag_arbitrator 拦截，不得覆写 GlobalDragState 或叠加 HUD。
        let elevated_flags =
            rt.notify_elevated_drag_hover(true, Some(dir_rect.center()), (100, 100));
        assert_eq!(elevated_flags, DirtyFlags::NONE);
        assert_eq!(
            rt.global_drag_state().kind,
            kind,
            "elevated drag hover must not overwrite GlobalDragState during {kind:?}"
        );
        assert!(
            rt.active_managed_external_drag_hud_spec().is_none(),
            "elevated drag hover must not overlay HUD during {kind:?}"
        );
        match kind {
            ActiveDragKind::MarqueeSelect { region_id, .. } => {
                assert!(rt.finish_marquee_select(region_id));
            }
            ActiveDragKind::ItemReorder {
                list_id, item_id, ..
            } => {
                assert!(rt.finish_item_reorder(list_id, item_id));
            }
            other => {
                assert!(rt.end_workspace_drag(other));
            }
        }
        let _ = rt.step_logic_frame(0.016);
    }
}

#[test]
fn os_external_drag_probe_backfill_reverts_incompatible_path_picker_without_blocking() {
    let tmp = TestTempDir::new("probe_backfill");
    let folder = tmp.path().join("OnlyDir");
    std::fs::create_dir(&folder).expect("create folder");

    let mut rt = AppRuntime::new(DropTestApp, Vec2::new(720.0, 600.0));
    let _ = rt.step_logic_frame(0.016);

    // 拖入真实目录但光标在空白处：等待异步探测完成并由主循环 poll_async 回填 GlobalDragState。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Hover,
        pos: Some((10.0, 580.0)),
        negotiated_effect: DropEffect::Copy,
        payload: PlatformDragPayload::from_files(vec![folder]),
        ..InboundDragEvent::default()
    });
    wait_probe_done(&rt);
    let _ = rt.poll_async();
    let _ = rt.step_logic_frame(0.016);

    // 探测回填后 GlobalDragState 已知为目录：Directory PathPicker 保持 Standby，File PathPicker 自动退回静默 Normal。
    assert!(
        rt.widget_rect(PathPickerDesc::drop_hint_key(KEY_DIR_PICKER))
            .is_some(),
        "Directory PathPicker must stay Standby after probe confirms directory"
    );
    assert!(
        rt.widget_rect(PathPickerDesc::drop_hint_key(KEY_FILE_PICKER))
            .is_none(),
        "File PathPicker must revert to silent Normal once async probe confirms directory"
    );
}

#[test]
fn in_app_data_drag_release_on_path_picker_enforces_adr0140_guard_and_consumption() {
    use unbound_workspace::DragPayloadSummary;

    let tmp = TestTempDir::new("in_app_drop");
    let folder = tmp.path().join("InAppFolder");
    std::fs::create_dir(&folder).expect("create folder");
    let expected_dir = folder.to_string_lossy().into_owned();

    let mut rt = AppRuntime::new(DropTestApp, Vec2::new(720.0, 600.0));
    let _ = rt.step_logic_frame(0.016);

    let dir_center = rt.widget_rect(KEY_DIR_PICKER).expect("dir rect").center();
    let file_center = rt.widget_rect(KEY_FILE_PICKER).expect("file rect").center();
    let origin = Vec2::new(10.0, 580.0);

    let make_dir_summary = || DragPayloadSummary::from_directory(folder.clone());

    // 1. Arming 态极速松手（< 220ms）必须被 DragGuardSession 拦截静默复位，不得改值。
    let _ = rt.pointer_move(origin);
    rt.begin_data_drag(make_dir_summary())
        .expect("begin arming drag");
    let _ = rt.pointer_move(dir_center);
    let _ = rt.step_logic_frame(0.050);
    let _ = rt.pointer_up(dir_center, PointerButton::Left);
    assert_eq!(rt.state().dir_path, "/initial/dir");
    assert!(rt.state().dir_commits.is_empty());
    assert!(rt.take_last_path_picker_drop_outcome().is_none());
    assert!(!rt.last_data_drag_consumed_by_widget());
    assert!(!rt.global_drag_state().is_active());

    // 2. 拖出 Armed 后回原点（<= 14dp）松手必须被拦截静默复位，不得改值。
    let _ = rt.pointer_move(dir_center);
    rt.begin_data_drag(make_dir_summary())
        .expect("begin return-to-origin drag");
    let _ = rt.pointer_move(origin);
    for _ in 0..16 {
        let _ = rt.step_logic_frame(0.020);
    }
    let _ = rt.pointer_move(dir_center);
    for _ in 0..6 {
        let _ = rt.step_logic_frame(0.020);
    }
    let _ = rt.pointer_up(dir_center, PointerButton::Left);
    assert_eq!(rt.state().dir_path, "/initial/dir");
    assert!(rt.state().dir_commits.is_empty());
    assert!(rt.take_last_path_picker_drop_outcome().is_none());
    assert!(!rt.global_drag_state().is_active());

    // 3. 完整防误触闭环（Armed >= 220ms + Reversible 驻留 >= 60ms）：签发 DropCommitGrant -> 回填 + on_change + on_commit + consumed_by_widget=true。
    let _ = rt.pointer_move(origin);
    rt.begin_data_drag(make_dir_summary())
        .expect("begin armed commit drag");
    let _ = rt.pointer_move(dir_center);
    for _ in 0..16 {
        let _ = rt.step_logic_frame(0.020);
    }
    let _ = rt.pointer_up(dir_center, PointerButton::Left);
    assert_eq!(rt.state().dir_path, expected_dir);
    assert_eq!(rt.state().dir_commits, vec![expected_dir.clone()]);
    assert!(matches!(
        rt.take_last_path_picker_drop_outcome(),
        Some(PathPickerDropOutcome::Accepted {
            root_key: KEY_DIR_PICKER,
            ..
        })
    ));
    assert!(rt.last_data_drag_consumed_by_widget());
    assert!(!rt.global_drag_state().is_active());

    // 4. Armed 态松手落到不兼容的 File PathPicker 上：拒绝且 consumed_by_widget=true，不改值。
    let _ = rt.pointer_move(origin);
    rt.begin_data_drag(make_dir_summary())
        .expect("begin armed reject drag");
    let _ = rt.pointer_move(file_center);
    for _ in 0..16 {
        let _ = rt.step_logic_frame(0.020);
    }
    let (ended, consumed) = rt.end_data_drag_with_consumption();
    assert!(ended);
    assert!(
        consumed,
        "rejected PathPicker drop must still consume the drop"
    );
    assert!(matches!(
        rt.take_last_path_picker_drop_outcome(),
        Some(PathPickerDropOutcome::Rejected {
            root_key: KEY_FILE_PICKER,
            reason: PathPickerDropRejection::RequiresFile,
            ..
        })
    ));
    assert_eq!(rt.state().file_path, "/initial/file.png");
    assert!(rt.state().file_commits.is_empty());

    // 5. 模态阻断：打开模态后底层 PathPicker 不可被应用内拖拽命中，模态内 PathPicker 可正常投放。
    rt.state_mut().show_modal = true;
    let _ = rt.step_logic_frame(0.016);
    let modal_center = rt
        .widget_rect(KEY_MODAL_PICKER)
        .expect("modal picker rect")
        .center();

    let _ = rt.pointer_move(origin);
    rt.begin_data_drag(make_dir_summary())
        .expect("begin modal drag");
    let _ = rt.pointer_move(modal_center);
    for _ in 0..16 {
        let _ = rt.step_logic_frame(0.020);
    }
    let _ = rt.pointer_up(modal_center, PointerButton::Left);
    assert_eq!(rt.state().modal_path, expected_dir);
    assert!(rt.last_data_drag_consumed_by_widget());
}

#[test]
fn external_drag_drop_and_cancel_sync_context_last_drag_consumed_by_widget() {
    let tmp = TestTempDir::new("ext_consumed_sync");
    let folder = tmp.path().join("SyncedDir");
    std::fs::create_dir(&folder).expect("create folder");

    let mut rt = AppRuntime::new(DropTestApp, Vec2::new(720.0, 600.0));
    let _ = rt.step_logic_frame(0.016);
    let dir_center = rt.widget_rect(KEY_DIR_PICKER).expect("dir rect").center();

    // 1. OS 外部 Drop 命中 PathPicker：运行时与 AppContext 均同步报告 consumed_by_widget == true。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Hover,
        pos: Some((dir_center.x, dir_center.y)),
        negotiated_effect: DropEffect::Copy,
        payload: PlatformDragPayload::from_files(vec![folder.clone()]),
        ..InboundDragEvent::default()
    });
    wait_probe_done(&rt);
    let (_, consumed_hit) = rt.notify_inbound_drag_event_with_consumption(InboundDragEvent {
        phase: InboundDragPhase::Drop,
        pos: Some((dir_center.x, dir_center.y)),
        negotiated_effect: DropEffect::Copy,
        payload: PlatformDragPayload::from_files(vec![folder.clone()]),
        ..InboundDragEvent::default()
    });
    assert!(consumed_hit);
    assert!(rt.context().last_drag_consumed_by_widget());

    // 2. OS 外部 Drop 落在空白区域：AppContext 同步清零为 false，不残留上一次命中结果。
    let (_, consumed_miss) = rt.notify_inbound_drag_event_with_consumption(InboundDragEvent {
        phase: InboundDragPhase::Drop,
        pos: Some((10.0, 580.0)),
        negotiated_effect: DropEffect::Copy,
        payload: PlatformDragPayload::from_files(vec![folder.clone()]),
        ..InboundDragEvent::default()
    });
    assert!(!consumed_miss);
    assert!(!rt.context().last_drag_consumed_by_widget());

    // 3. 悬停命中后取消外部拖拽会话：AppContext 同步清零为 false。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Hover,
        pos: Some((dir_center.x, dir_center.y)),
        negotiated_effect: DropEffect::Copy,
        payload: PlatformDragPayload::from_files(vec![folder]),
        ..InboundDragEvent::default()
    });
    assert!(rt.context().last_drag_consumed_by_widget());
    let _ = rt.cancel_external_drag_session();
    assert!(!rt.context().last_drag_consumed_by_widget());
}

#[test]
fn in_app_drag_guard_phase_tick_bumps_drag_generation_when_pointer_is_stationary() {
    use unbound_workspace::{DragGuardPhase, DragPayloadSummary};

    let mut rt = AppRuntime::new(DropTestApp, Vec2::new(720.0, 600.0));
    let _ = rt.step_logic_frame(0.016);

    let origin = Vec2::new(10.0, 580.0);
    let _ = rt.pointer_move(origin);
    rt.begin_data_drag(DragPayloadSummary::from_directory("/tmp/stationary_guard"))
        .expect("begin stationary drag");
    // 移出死区进入 Arming 后保持指针完全静止，仅靠帧时钟推进跃迁至 Armed。
    let _ = rt.pointer_move(Vec2::new(40.0, 580.0));
    let _ = rt.step_logic_frame(0.016);
    assert_eq!(rt.global_drag_state().guard_phase, DragGuardPhase::Arming);
    let gen_before_armed = rt.global_drag_state().generation();

    for _ in 0..20 {
        let _ = rt.step_logic_frame(0.020);
        if rt.global_drag_state().guard_phase == DragGuardPhase::Armed {
            break;
        }
    }
    assert_eq!(rt.global_drag_state().guard_phase, DragGuardPhase::Armed);
    assert!(
        rt.global_drag_state().generation() > gen_before_armed,
        "guard_phase transition via frame tick must bump drag_generation for Memo invalidation"
    );
    assert_eq!(
        rt.context().global_drag_state().generation(),
        rt.global_drag_state().generation()
    );
    assert_eq!(
        rt.context().global_drag_state().guard_phase,
        DragGuardPhase::Armed
    );
    rt.cancel_data_drag();
}
