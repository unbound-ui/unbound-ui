//! `ViewBuilder::redacted_skeleton_scope` 延迟 `layout_pending` 回放无头集成测试（P0-2）。

use unbound_abi::{Dim, RawNodeDesc};
use unbound_app::prelude::{ButtonDesc, TextStyle};
use unbound_app::{
    AppContext, AppEvent, AppRuntime, Application, EventOutcome, Live, Role, ViewBuilder,
};
use unbound_gpu::data::{GpuPrimitiveInstance, PrimType};
use unbound_math::{Rect, Vec2};
use unbound_widgets::{LoadingTierPolicy, SkeletonPreset};

const SCOPE_KEY: u64 = 71_001;
const INNER_CONTAINER_KEY: u64 = 71_002;
const INNER_TEXT_KEY: u64 = 71_003;
const INNER_BUTTON_KEY: u64 = 71_004;

#[derive(Default)]
struct RedactionScopeTestState {
    loading: bool,
}

struct RedactionScopeTestApp;

impl Application for RedactionScopeTestApp {
    type State = RedactionScopeTestState;

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {
        Self::State { loading: true }
    }

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, state: &Self::State, ui: &mut ViewBuilder<'_>) {
        let policy = LoadingTierPolicy::silent_then_skeleton(
            0,
            SkeletonPreset::List {
                rows: 2,
                row_height: 40.0,
                gap: 8.0,
                show_leading: true,
            },
        );
        ui.redacted_skeleton_scope(SCOPE_KEY, state.loading, policy, "Loading panel", |scope| {
            let inner = RawNodeDesc::container()
                .column()
                .width(Dim::px(240.0))
                .height(Dim::px(120.0));
            scope.container(INNER_CONTAINER_KEY, inner, |col| {
                col.text(INNER_TEXT_KEY, "Sensitive title", TextStyle::default());
                col.button(
                    INNER_BUTTON_KEY,
                    ButtonDesc::new(Rect::new(0.0, 0.0, 140.0, 36.0), "Action"),
                );
            });
        });
    }
}

#[test]
fn redacted_skeleton_scope_redacts_deferred_layout_pending_widgets() {
    let mut rt = AppRuntime::new(RedactionScopeTestApp, Vec2::new(400.0, 300.0));
    rt.set_reduced_motion(true);
    rt.state_mut().loading = true;
    rt.invalidate();
    let _report = rt.frame(0.016);

    let scene = rt.scene();
    // 1. 不变量 I1：延迟发射的子节点不得注册任何命中热区或焦点节点。
    assert!(
        scene.regions.is_empty(),
        "deferred widgets inside redacted_skeleton_scope must emit zero hit regions, got {}",
        scene.regions.len()
    );
    assert_eq!(
        rt.focus_tree().node_count(),
        0,
        "deferred widgets inside redacted_skeleton_scope must emit zero focus nodes"
    );

    // 2. 子节点不得泄露独立无障碍节点；外层宿主保留 Role::Status + Live::Polite + busy。
    assert!(
        rt.semantics().get(INNER_CONTAINER_KEY).is_none(),
        "inner container must not expose a11y node inside redaction scope"
    );
    assert!(
        rt.semantics().get(INNER_TEXT_KEY).is_none(),
        "inner text must not expose a11y node inside redaction scope"
    );
    assert!(
        rt.semantics().get(INNER_BUTTON_KEY).is_none(),
        "inner button must not expose a11y node inside redaction scope"
    );

    let host_sem = rt
        .semantics()
        .get(SCOPE_KEY)
        .expect("outer redaction scope host must retain status a11y node");
    assert_eq!(host_sem.role, Role::Status);
    assert_eq!(host_sem.live, Some(Live::Polite));
    assert_eq!(host_sem.value, "busy");

    // 3. 子树图元已投影为骨架 RoundedRect 块。
    let rounded_rect_count = scene
        .primitives
        .iter()
        .filter(|prim| {
            GpuPrimitiveInstance::unpack_type(prim.prim_type_and_flags).0 == PrimType::RoundedRect
        })
        .count();
    assert!(
        rounded_rect_count > 0,
        "redacted deferred widgets should emit skeleton RoundedRect primitives"
    );
}
