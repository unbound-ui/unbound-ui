use accesskit::NodeId as AkNodeId;
use unbound_abi::{Align, Dim, Edges, RawNodeDesc};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, DirtyFlags, EventOutcome, ViewBuilder,
};
use unbound_math::{Rect, Vec2};
use unbound_widgets::{ButtonDesc, ButtonSize, ButtonVariant};

const VIEWPORT_SIZE: Vec2 = Vec2::new(800.0, 600.0);
const ROOT_CONTAINER_KEY: u64 = 0x9300_0001;
const BTN_PRIMARY_KEY: u64 = 0x9300_0002;
const BTN_SECONDARY_KEY: u64 = 0x9300_0003;

struct IncrementalSemanticsState {
    primary_label: &'static str,
    show_secondary: bool,
}

struct IncrementalSemanticsApp;

impl Application for IncrementalSemanticsApp {
    type State = IncrementalSemanticsState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        IncrementalSemanticsState {
            primary_label: "Alpha",
            show_secondary: true,
        }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::new(DirtyFlags::NONE)
    }

    fn view(&mut self, state: &Self::State, view: &mut ViewBuilder<'_>) {
        view.container(
            ROOT_CONTAINER_KEY,
            RawNodeDesc::container()
                .column()
                .align(Align::FlexStart)
                .gap(8.0)
                .width(Dim::percent(100.0))
                .height(Dim::percent(100.0))
                .padding(Edges::all(24.0)),
            |root| {
                root.button(
                    BTN_PRIMARY_KEY,
                    ButtonDesc::new(Rect::ZERO, state.primary_label)
                        .with_size(ButtonSize::Sm)
                        .with_variant(ButtonVariant::Primary),
                );
                if state.show_secondary {
                    root.button(
                        BTN_SECONDARY_KEY,
                        ButtonDesc::new(Rect::ZERO, "Secondary")
                            .with_size(ButtonSize::Sm)
                            .with_variant(ButtonVariant::Secondary),
                    );
                }
            },
        );
    }
}

#[test]
fn steady_repaint_frame_emits_no_redundant_accesskit_update() {
    let mut rt = AppRuntime::new(IncrementalSemanticsApp, VIEWPORT_SIZE);
    let _ = rt.frame(0.016);

    let initial = rt
        .take_accessibility_update()
        .expect("first frame must emit initial AccessKit snapshot");
    assert!(initial.tree.is_some());
    assert!(rt.semantics().is_initialized());
    assert_eq!(rt.semantics().updates(), 1);

    rt.invalidate_paint();
    let _ = rt.frame(0.016);
    assert!(
        rt.take_accessibility_update().is_none(),
        "unchanged paint frame must emit no AccessKit update"
    );
    assert_eq!(rt.semantics().updates(), 1);

    rt.invalidate();
    let _ = rt.frame(0.016);
    assert!(
        rt.take_accessibility_update().is_none(),
        "unchanged full rebuild must emit no AccessKit update"
    );
    assert_eq!(rt.semantics().updates(), 1);
}

#[test]
fn single_button_label_change_emits_o1_incremental_update() {
    let mut rt = AppRuntime::new(IncrementalSemanticsApp, VIEWPORT_SIZE);
    let _ = rt.frame(0.016);

    let initial = rt
        .take_accessibility_update()
        .expect("first frame must emit initial AccessKit snapshot");
    assert!(initial.tree.is_some());

    rt.state_mut().primary_label = "Bravo";
    rt.invalidate_paint();
    let _ = rt.frame(0.016);

    let delta = rt
        .take_accessibility_update()
        .expect("label change must emit incremental AccessKit delta");
    assert!(delta.tree.is_none());
    assert_eq!(delta.nodes.len(), 1);
    assert_eq!(delta.nodes[0].0, AkNodeId(BTN_PRIMARY_KEY));
    assert_eq!(delta.nodes[0].1.label(), Some("Bravo"));

    rt.invalidate_paint();
    let _ = rt.frame(0.016);
    assert!(rt.take_accessibility_update().is_none());
}

#[test]
fn vanished_widget_is_swept_and_emits_removal_update() {
    let mut rt = AppRuntime::new(IncrementalSemanticsApp, VIEWPORT_SIZE);
    let _ = rt.frame(0.016);
    let _ = rt
        .take_accessibility_update()
        .expect("first frame must emit initial AccessKit snapshot");
    assert!(rt.semantics().get(BTN_SECONDARY_KEY).is_some());

    rt.state_mut().show_secondary = false;
    rt.invalidate();
    let _ = rt.frame(0.016);

    assert!(rt.semantics().get(BTN_SECONDARY_KEY).is_none());
    assert!(rt.semantics().get(BTN_PRIMARY_KEY).is_some());

    let delta = rt
        .take_accessibility_update()
        .expect("unmounted widget must emit structural removal update");
    assert!(delta.tree.is_none());
    let root_id = AkNodeId(rt.semantics().root());
    let root_node = delta
        .nodes
        .iter()
        .find(|(id, _)| *id == root_id)
        .map(|(_, node)| node)
        .expect("root node must be included in structural removal update");
    assert!(
        !root_node.children().contains(&AkNodeId(BTN_SECONDARY_KEY)),
        "removed widget must be detached from root children"
    );
    assert!(
        root_node.children().contains(&AkNodeId(BTN_PRIMARY_KEY)),
        "surviving widget must remain attached to root children"
    );

    rt.invalidate_paint();
    let _ = rt.frame(0.016);
    assert!(rt.take_accessibility_update().is_none());
}
