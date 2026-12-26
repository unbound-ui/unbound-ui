use showcase::pages::PageId;
use showcase::pages::path_picker::{
    KEY_BTN_SAMPLE_GARBAGE, KEY_BTN_TOGGLE_RELATIVE, KEY_DRAG_CHIP_FOLDER, KEY_PP_DIRECTORY,
    KEY_PP_FILE_DROP, KEY_PP_IMAGE_FILE, KEY_PP_RELATIVE_COMPARE, KEY_PP_SAVE_JSON,
};
use showcase::shell::GalleryApp;
use unbound_app::AppRuntime;
use unbound_input::PointerButton;
use unbound_math::Vec2;
use unbound_widgets::{PathPickerDesc, PathPickerDropRejection};

#[test]
fn path_picker_page_renders_validation_and_in_app_drag_drop_lifecycle() {
    let mut rt = AppRuntime::new(GalleryApp::new(), Vec2::new(1280.0, 960.0));
    rt.application_mut().navigate(PageId::PathPicker);
    let _ = rt.step_logic_frame(0.016);

    let dir_rect = rt
        .widget_rect(KEY_PP_DIRECTORY)
        .expect("directory PathPicker rect");
    let img_rect = rt
        .widget_rect(KEY_PP_IMAGE_FILE)
        .expect("image PathPicker rect");
    assert!(rt.widget_rect(KEY_PP_SAVE_JSON).is_some());
    assert!(rt.widget_rect(KEY_PP_RELATIVE_COMPARE).is_some());
    assert!(rt.widget_rect(KEY_PP_FILE_DROP).is_some());
    let chip_rect = rt
        .widget_rect(KEY_DRAG_CHIP_FOLDER)
        .expect("folder drag chip rect");
    let garbage_btn = rt
        .widget_rect(KEY_BTN_SAMPLE_GARBAGE)
        .expect("inject gibberish button rect");
    let rel_toggle = rt
        .widget_rect(KEY_BTN_TOGGLE_RELATIVE)
        .expect("relative toggle switch rect");

    let _ = rt.pointer_move(garbage_btn.center());
    let _ = rt.pointer_down(garbage_btn.center(), PointerButton::Left);
    let _ = rt.pointer_up(garbage_btn.center(), PointerButton::Left);
    let _ = rt.step_logic_frame(0.016);
    assert_eq!(rt.application().state.path_picker_demo.dir_path, "asdfgh");
    assert_eq!(
        rt.widget_rect(KEY_PP_DIRECTORY).unwrap(),
        dir_rect,
        "error state must preserve 0x0px vertical geometry"
    );

    let input_rect = rt
        .widget_rect(PathPickerDesc::input_key(KEY_PP_DIRECTORY))
        .expect("directory input rect");
    let _ = rt.pointer_move(input_rect.center());
    let _ = rt.pointer_down(input_rect.center(), PointerButton::Left);
    let _ = rt.pointer_up(input_rect.center(), PointerButton::Left);
    let _ = rt.step_logic_frame(0.016);
    assert!(
        rt.widget_rect(PathPickerDesc::validation_tooltip_key(KEY_PP_DIRECTORY))
            .is_some(),
        "focused invalid PathPicker must render zero-shift validation error bubble"
    );
    assert_eq!(rt.widget_rect(KEY_PP_DIRECTORY).unwrap(), dir_rect);

    let _ = rt.pointer_move(rel_toggle.center());
    let _ = rt.pointer_down(rel_toggle.center(), PointerButton::Left);
    let _ = rt.pointer_up(rel_toggle.center(), PointerButton::Left);
    let _ = rt.step_logic_frame(0.016);
    assert!(
        !rt.application()
            .state
            .path_picker_demo
            .allow_relative_compare
    );

    let start = chip_rect.center();
    let _ = rt.pointer_move(start);
    let _ = rt.pointer_down(start, PointerButton::Left);
    let drag_start_pos = Vec2::new(start.x + 20.0, start.y + 20.0);
    let _ = rt.pointer_move(drag_start_pos);
    let _ = rt.step_logic_frame(0.016);

    assert!(
        rt.global_drag_state().is_in_app_data_drag(),
        "dragging virtual folder chip must start GlobalDragState in-app DataDrag"
    );
    assert!(
        rt.widget_rect(PathPickerDesc::drop_hint_key(KEY_PP_DIRECTORY))
            .is_some(),
        "compatible Directory PathPicker must enter Stage 1 Standby immediately"
    );
    assert!(
        rt.widget_rect(PathPickerDesc::drop_hint_key(KEY_PP_IMAGE_FILE))
            .is_none(),
        "incompatible Image File PathPicker must remain silent in Stage 1"
    );
    assert!(
        rt.file_drop_state(KEY_PP_FILE_DROP)
            .is_some_and(|s| s.is_standby()),
        "multi-file FileDrop must enter Standby on folder drag"
    );

    let _ = rt.pointer_move(img_rect.center());
    let _ = rt.step_logic_frame(0.016);
    assert_eq!(
        rt.path_picker_drop_target_snapshot().hovered_rejection,
        Some(PathPickerDropRejection::RequiresFile)
    );

    let _ = rt.pointer_move(dir_rect.center());
    let _ = rt.step_logic_frame(0.30);
    let _ = rt.pointer_move(Vec2::new(dir_rect.center().x + 1.0, dir_rect.center().y));
    let _ = rt.step_logic_frame(0.10);
    let _ = rt.pointer_up(dir_rect.center(), PointerButton::Left);
    let _ = rt.step_logic_frame(0.016);

    assert!(
        !rt.global_drag_state().is_active(),
        "GlobalDragState must return to idle after release"
    );
    assert_eq!(
        rt.application().state.path_picker_demo.dir_path,
        "/workspace/assets/references",
        "dropping virtual folder chip onto Directory PathPicker must commit normalized path"
    );
}
