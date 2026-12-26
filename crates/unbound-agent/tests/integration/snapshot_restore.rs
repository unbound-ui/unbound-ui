use std::any::Any;
use std::sync::Arc;

use accesskit::Role;
use unbound_agent::{AgentSession, OffscreenPixelSource};
use unbound_app::prelude::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, SemanticIntent,
    ViewBuilder,
};
use unbound_gpu::device::{gpu_test_guard, test_device};
use unbound_math::Vec2;
use unbound_widgets::ButtonDesc;

const LAYOUT_KEY: u64 = 9001;
const BUTTON_KEY: u64 = 104;
const STATUS_KEY: u64 = 106;

const BUTTON_TEXT: &str = "Reset counter";
const STATUS_NAME: &str = "Click count";

const VIEW_WIDTH: u32 = 640;
const VIEW_HEIGHT: u32 = 480;

struct SnapshotApp;

#[derive(Clone)]
struct SnapshotState {
    clicks: u32,
}

impl Application for SnapshotApp {
    type State = SnapshotState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        SnapshotState { clicks: 0 }
    }

    fn reduce(
        &mut self,
        state: &mut Self::State,
        event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        let dirty = match event {
            AppEvent::Click { node, .. } if node == BUTTON_KEY => {
                state.clicks += 1;
                DirtyFlags::PAINT | DirtyFlags::A11Y
            }
            _ => DirtyFlags::NONE,
        };
        EventOutcome::new(dirty)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder) {
        view.column(LAYOUT_KEY, |col| {
            col.text_primary(STATUS_KEY, format!("count {}", state.clicks), 14.0, 400);
            col.button(BUTTON_KEY, ButtonDesc::label(BUTTON_TEXT));
        });
        view.declare_semantics(
            STATUS_KEY,
            SemanticIntent::new(Role::Status, STATUS_NAME)
                .with_value(format!("count {}", state.clicks)),
        );
    }

    fn snapshot_state(&self, state: &Self::State) -> Option<Arc<dyn Any>> {
        Some(Arc::new(state.clone()))
    }

    fn restore_state(&mut self, state: &mut Self::State, snapshot: &dyn Any) {
        if let Some(snapshot) = snapshot.downcast_ref::<SnapshotState>() {
            *state = snapshot.clone();
        }
    }
}

struct PlainApp;

impl Application for PlainApp {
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
        view.column(LAYOUT_KEY, |col| {
            col.button(BUTTON_KEY, ButtonDesc::label(BUTTON_TEXT));
        });
    }
}

fn offscreen_source() -> Option<OffscreenPixelSource> {
    let _guard = gpu_test_guard();
    let gpu = test_device()?;
    OffscreenPixelSource::with_gpu(gpu, VIEW_WIDTH, VIEW_HEIGHT, 1.0).ok()
}

#[test]
fn restoring_brings_the_interface_back() {
    let Some(mut source) = offscreen_source() else {
        return;
    };
    let mut runtime = AppRuntime::new(
        SnapshotApp,
        Vec2::new(VIEW_WIDTH as f32, VIEW_HEIGHT as f32),
    );
    runtime.frame(1.0 / 60.0);
    let mut session = AgentSession::new(&mut runtime);

    let snapshot = session.snapshot();
    assert!(snapshot.is_restorable());
    assert!(snapshot.semantics_len() > 0);

    let tree_before = session.view().to_tree();
    let pixels_before = session
        .capture_offscreen(&mut source)
        .expect("the capture must succeed")
        .pixels
        .to_vec();

    let button = session
        .find(Role::Button, BUTTON_TEXT)
        .expect("the button must exist");
    session.click(button).expect("the click must succeed");
    let tree_after = session.view().to_tree();
    assert_ne!(
        tree_before, tree_after,
        "the click must change the semantics tree"
    );

    session
        .restore(&snapshot)
        .expect("the restore must succeed");

    let tree_restored = session.view().to_tree();
    assert_eq!(
        tree_before, tree_restored,
        "the restored semantics tree must match the original one"
    );

    let pixels_restored = session
        .capture_offscreen(&mut source)
        .expect("the capture must succeed")
        .pixels
        .to_vec();
    assert_eq!(
        pixels_before, pixels_restored,
        "the restored pixels must match the original ones"
    );
}

#[test]
fn restoring_without_state_support_fails_loudly() {
    let mut runtime = AppRuntime::new(PlainApp, Vec2::new(VIEW_WIDTH as f32, VIEW_HEIGHT as f32));
    runtime.frame(1.0 / 60.0);
    let mut session = AgentSession::new(&mut runtime);

    let snapshot = session.snapshot();
    assert!(!snapshot.is_restorable());
    let error = session
        .restore(&snapshot)
        .expect_err("the restore must fail");
    assert_eq!(
        error.describe(),
        "the application does not provide state snapshots"
    );
}
