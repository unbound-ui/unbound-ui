use unbound_app::AppRuntime;
use unbound_math::Vec2;
use unbound_widgets::diff::SceneDiff;

use showcase::frame_plan::{frame_size, needs_rebuild, upload_plan};
use showcase::pages::PageId;
use showcase::runtime_app::GalleryRuntime;

fn runtime() -> AppRuntime<GalleryRuntime> {
    AppRuntime::new(GalleryRuntime::new(), Vec2::new(1280.0, 800.0))
}

#[test]
fn the_layout_follows_the_committed_extent() {
    let size = frame_size((1920, 1040), 1.0);
    assert_eq!(size.physical, (1920, 1040));
    assert_eq!(size.logical, (1920.0, 1040.0));

    let zoomed = frame_size((1920, 1040), 2.0);
    assert_eq!(zoomed.physical, (1920, 1040));
    assert_eq!(zoomed.logical, (960.0, 520.0));
}

#[test]
fn a_one_pixel_difference_does_not_rebuild_forever() {
    assert!(
        !needs_rebuild((1920, 1040), (1920, 1040), false),
        "the request did not change, so the chain is fine"
    );
    assert!(
        needs_rebuild((1921, 1040), (1920, 1040), false),
        "the window asked for a different size"
    );
    assert!(
        needs_rebuild((1920, 1040), (1920, 1040), true),
        "the driver asked for a rebuild"
    );
}

#[test]
fn a_dropped_frame_is_repaired_by_a_full_upload() {
    let mut runtime = runtime();
    let first = runtime.frame(0.0);
    assert_eq!(
        first.diff,
        SceneDiff::Whole,
        "the first frame has no predecessor"
    );

    runtime
        .application_mut()
        .shell_mut()
        .navigate(PageId::Telemetry);
    runtime.invalidate();
    let dropped = runtime.frame(0.0);
    assert_ne!(dropped.diff, SceneDiff::Identical);

    let next = runtime.frame(0.0);
    assert_eq!(
        next.diff,
        SceneDiff::Identical,
        "the base moved on when the frame was rebuilt"
    );

    let plan = upload_plan(7, &next.diff, true);
    assert!(
        plan.ranges.is_empty(),
        "a patch would repair the wrong slices"
    );
    assert_ne!(
        plan.generation, 7,
        "the generation has to move so the renderer re-uploads everything"
    );
}

#[test]
fn an_uploaded_frame_keeps_its_patch() {
    let diff = SceneDiff::Ranges(vec![(3, 4)]);
    let plan = upload_plan(7, &diff, false);
    assert_eq!(plan.ranges, &[(3, 4)]);
    assert_eq!(plan.generation, 7);
}

#[test]
fn a_shape_change_moves_the_generation() {
    let plan = upload_plan(7, &SceneDiff::Whole, false);
    assert_eq!(plan.generation, 8);
    assert!(plan.ranges.is_empty());
}

#[test]
fn the_page_reflows_for_the_presented_size() {
    let mut runtime = runtime();
    let _ = runtime.frame(0.0);
    let wide = runtime.application().shell().layout.content.size.x;

    let presented = frame_size((2560, 1400), 1.0);
    runtime.resize(Vec2::new(presented.logical.0, presented.logical.1));
    let _ = runtime.frame(0.0);
    let wider = runtime.application().shell().layout.content.size.x;

    assert!(
        wider > wide,
        "the page did not reflow for the new size: {wider} <= {wide}"
    );
    assert!(
        (runtime.application().shell().layout.viewport.size.x - 2560.0).abs() < 1.0,
        "the shell laid out for a stale viewport"
    );
}
