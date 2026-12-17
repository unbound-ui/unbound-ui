//! 全局拖拽状态上下文（`GlobalDragState`）单源汇流、世代递增与 `MemoContextStamp` 失效契约测试（#2145）。

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use unbound_app::{
    ActiveDragKind, AppContext, AppEvent, AppRuntime, Application, DragEntryKind, DragPathEntry,
    DragPayloadSummary, DropEffect, EventOutcome, ViewBuilder, ViewContext,
};
use unbound_math::Vec2;
use unbound_platform::{InboundDragEvent, InboundDragPhase, PlatformDragPayload};

#[derive(Default)]
struct ObservedDragFrame {
    active_kind: ActiveDragKind,
    drag_generation: u64,
    memo_builds: u32,
    payload_label: Option<String>,
    payload_probe_pending: Option<bool>,
    first_entry_kind: Option<DragEntryKind>,
}

struct DragProbeApp {
    observed: Rc<RefCell<ObservedDragFrame>>,
}

impl Application for DragProbeApp {
    type State = ();

    fn init(&mut self, _ctx: &mut AppContext) -> Self::State {}

    fn reduce(
        &mut self,
        _state: &mut Self::State,
        _event: AppEvent,
        _ctx: &mut AppContext,
    ) -> EventOutcome {
        EventOutcome::default()
    }

    fn view(&mut self, _state: &Self::State, view: &mut ViewBuilder<'_>) {
        let gds = view.global_drag_state().clone();
        {
            let mut obs = self.observed.borrow_mut();
            obs.active_kind = view.ctx.active_drag_kind;
            obs.drag_generation = view.ctx.drag_generation;
            obs.payload_label = gds.payload().and_then(|p| p.primary_label.clone());
            obs.payload_probe_pending = gds.payload().map(|p| p.probe_pending);
            obs.first_entry_kind = gds.payload().and_then(|p| p.files.first().map(|e| e.kind));
        }

        let obs_clone = Rc::clone(&self.observed);
        view.memo(0xD2A6_0001, 1, move |v| {
            obs_clone.borrow_mut().memo_builds += 1;
            let _ = v.global_drag_state().generation();
        });
    }
}

#[test]
fn view_context_remains_copy_and_in_app_data_drag_invalidates_memo_on_every_transition() {
    fn assert_copy<T: Copy>() {}
    assert_copy::<ViewContext>();

    let observed = Rc::new(RefCell::new(ObservedDragFrame::default()));
    let mut rt = AppRuntime::new(
        DragProbeApp {
            observed: Rc::clone(&observed),
        },
        Vec2::new(800.0, 600.0),
    );

    // 第 1 帧首次构建，第 2 帧无状态变化命中 Memo 缓存。
    let _ = rt.frame(0.016);
    assert_eq!(observed.borrow().memo_builds, 1);
    assert_eq!(observed.borrow().drag_generation, 0);
    assert_eq!(observed.borrow().active_kind, ActiveDragKind::None);

    let _ = rt.frame(0.016);
    assert_eq!(observed.borrow().memo_builds, 1);

    // 起拖：generation 单调递增、MemoContextStamp 自动失效、仲裁器拒绝并发抢占。
    let summary = DragPayloadSummary::from_directory("Z:\\Assets\\references");
    rt.begin_data_drag(summary)
        .expect("begin_data_drag should succeed");
    let gen_after_begin = rt.global_drag_state().generation();
    assert!(gen_after_begin > 0);
    assert!(rt.global_drag_state().is_in_app_data_drag());
    assert!(rt.begin_marquee_select(42).is_err());

    let _ = rt.frame(0.016);
    assert_eq!(observed.borrow().memo_builds, 2);
    assert_eq!(observed.borrow().drag_generation, gen_after_begin);
    assert!(observed.borrow().active_kind.is_data_drag());
    assert_eq!(
        observed.borrow().payload_label.as_deref(),
        Some("references")
    );
    assert_eq!(
        observed.borrow().first_entry_kind,
        Some(DragEntryKind::Directory)
    );

    // 更新载荷与效果：generation 再次递增并失效缓存。
    let updated = DragPayloadSummary::from_files([DragPathEntry::file("Z:\\Assets\\hero.png")]);
    assert!(rt.update_data_drag(
        Some(updated),
        Some(Vec2::new(120.0, 180.0)),
        Some(DropEffect::Move),
    ));
    let gen_after_update = rt.global_drag_state().generation();
    assert!(gen_after_update > gen_after_begin);
    assert_eq!(rt.global_drag_state().effect(), DropEffect::Move);

    let _ = rt.frame(0.016);
    assert_eq!(observed.borrow().memo_builds, 3);
    assert_eq!(observed.borrow().drag_generation, gen_after_update);
    assert_eq!(observed.borrow().payload_label.as_deref(), Some("hero.png"));
    assert_eq!(
        observed.borrow().first_entry_kind,
        Some(DragEntryKind::File)
    );

    // 正常结束：复位空闲态并递增 generation。
    assert!(rt.end_data_drag());
    let gen_after_end = rt.global_drag_state().generation();
    assert!(gen_after_end > gen_after_update);
    assert!(!rt.global_drag_state().is_active());

    let _ = rt.frame(0.016);
    assert_eq!(observed.borrow().memo_builds, 4);
    assert_eq!(observed.borrow().active_kind, ActiveDragKind::None);
    assert_eq!(observed.borrow().payload_label, None);

    // 二次起拖 + 取消：同样单调递增 generation 并复位。
    rt.begin_data_drag(DragPayloadSummary::from_directory("/tmp/demo"))
        .expect("second begin_data_drag should succeed");
    let gen_second_begin = rt.global_drag_state().generation();
    assert!(gen_second_begin > gen_after_end);
    assert!(rt.cancel_data_drag());
    let gen_after_cancel = rt.global_drag_state().generation();
    assert!(gen_after_cancel > gen_second_begin);
    assert!(!rt.global_drag_state().is_active());
}

#[test]
fn external_inbound_drag_and_async_probe_backfill_converge_into_global_drag_state() {
    let temp_dir: PathBuf = std::env::temp_dir();
    let observed = Rc::new(RefCell::new(ObservedDragFrame::default()));
    let mut rt = AppRuntime::new(
        DragProbeApp {
            observed: Rc::clone(&observed),
        },
        Vec2::new(800.0, 600.0),
    );

    let _ = rt.frame(0.016);
    let _ = rt.notify_inbound_drag_event(InboundDragEvent {
        phase: InboundDragPhase::Hover,
        payload: PlatformDragPayload::from_files(vec![temp_dir.clone()]),
        pos: Some((100.0, 100.0)),
        ..InboundDragEvent::default()
    });

    assert!(rt.global_drag_state().is_external_drag());
    let gen_hover = rt.global_drag_state().generation();
    assert!(gen_hover > 0);

    // 轮询后台异步探盘完成并回填 GlobalDragState。
    let deadline = Instant::now() + Duration::from_secs(2);
    while rt
        .global_drag_state()
        .payload()
        .is_some_and(|p| p.probe_pending)
        && Instant::now() < deadline
    {
        let _ = rt.poll_async();
        std::thread::sleep(Duration::from_millis(5));
    }

    let summary = rt
        .global_drag_state()
        .payload()
        .expect("external drag payload summary should exist");
    assert!(!summary.probe_pending);
    assert_eq!(summary.files.len(), 1);
    assert_eq!(summary.files[0].kind, DragEntryKind::Directory);
    let gen_after_probe = rt.global_drag_state().generation();
    assert!(gen_after_probe >= gen_hover);

    let _ = rt.frame(0.016);
    assert_eq!(
        observed.borrow().first_entry_kind,
        Some(DragEntryKind::Directory)
    );
    assert_eq!(observed.borrow().payload_probe_pending, Some(false));

    // Leave 离开窗口：清空全局拖拽状态并再次递增 generation。
    let _ = rt.notify_inbound_drag_event(InboundDragEvent::leave());
    assert!(!rt.global_drag_state().is_active());
    assert!(rt.global_drag_state().generation() > gen_after_probe);
}
