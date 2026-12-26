
use std::path::PathBuf;

use accesskit::Role;
use unbound_a11y::A11yNode;
use unbound_gpu::data::{PrimType, SubElement};
use unbound_input::{CursorKind, DragOver, HitRegion, PayloadArena, Shape};
use unbound_math::{Rect, Vec2};
use unbound_text::GlyphQuad;
use unbound_theme::Token;
use unbound_workspace::{
    DragGuardSession, DragPayload, DragPayloadSummary, DragTypeId, DropAcceptance, DropCommitGrant,
    DropContext, DropEffect, DropResponse, DropSafetyClass, DropTarget, DropTargetId,
    GlobalDragState, negotiate_drop_target, resolve_file_drop_effect,
};

use crate::primitive::{glyphs as emit_glyphs, instance, surface};
use crate::switch::CONTROL_LAYER;
use crate::{
    AlignX, AlignY, ControlState, TextCtx, UiWidget, WidgetInputEvent, WidgetOutput,
    WidgetReduceCtx, WidgetReduceOutcome,
};

pub const DROP_INSET: f32 = 8.0;
pub const DROP_DASH: f32 = 10.0;
pub const DROP_GAP: f32 = 7.0;
pub const DROP_RADIUS: f32 = 8.0;

#[derive(Clone, Debug, PartialEq)]
pub struct FileDropDesc {
    pub rect: Rect,
    pub label: String,
    pub hint: String,
    pub accept_multiple: bool,
    pub disabled: bool,
    pub z: u16,
    pub target_id: DropTargetId,
    pub safety: DropSafetyClass,
}

impl FileDropDesc {
    #[must_use]
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            label: String::new(),
            hint: String::new(),
            accept_multiple: true,
            disabled: false,
            z: 745,
            target_id: DropTargetId::new(1),
            safety: DropSafetyClass::Reversible,
        }
    }

    #[must_use]
    pub const fn with_target_id(mut self, target_id: DropTargetId) -> Self {
        self.target_id = target_id;
        self
    }

    #[must_use]
    pub const fn with_safety(mut self, safety: DropSafetyClass) -> Self {
        self.safety = safety;
        self
    }

    #[must_use]
    pub fn evaluate_drag_acceptance(&self, summary: &DragPayloadSummary) -> DropAcceptance {
        if self.disabled {
            return DropAcceptance::Incompatible("Drop zone is disabled".to_owned());
        }
        if summary.elevated_mode || summary.files.is_empty() {
            return DropAcceptance::Incompatible(
                "Only local files or folders are supported".to_owned(),
            );
        }
        if !self.accept_multiple && (summary.files.len() > 1 || summary.total_count > 1) {
            return DropAcceptance::Incompatible("Only a single file is accepted".to_owned());
        }
        if summary.probe_pending {
            return DropAcceptance::Optimistic;
        }
        DropAcceptance::Compatible
    }
}

const FILE_DROP_ACCEPTED_TYPES: &[DragTypeId] = &[DragTypeId::Files];

impl DropTarget for FileDropDesc {
    fn accepted_types(&self) -> &[DragTypeId] {
        FILE_DROP_ACCEPTED_TYPES
    }

    fn negotiate(&self, payload: &DragPayload, ctx: &DropContext) -> DropResponse {
        if self.disabled {
            return DropResponse::Reject {
                reason: "Drop zone is disabled".to_owned(),
            };
        }
        let Some(files) = payload.files() else {
            return DropResponse::Ignore;
        };
        if files.is_empty() {
            return DropResponse::Ignore;
        }
        if !self.accept_multiple && files.len() > 1 {
            return DropResponse::Reject {
                reason: "Only a single file is accepted".to_owned(),
            };
        }
        let effect = if ctx.is_external {
            DropEffect::Copy
        } else {
            resolve_file_drop_effect(ctx.modifiers, ctx.same_volume)
        };
        let label = if self.label.is_empty() {
            "File Drop Zone".to_owned()
        } else {
            self.label.clone()
        };
        DropResponse::Accept {
            effect,
            target_label: label,
            highlight_rect: Some([
                self.rect.origin.x,
                self.rect.origin.y,
                self.rect.size.x,
                self.rect.size.y,
            ]),
            safety: self.safety,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileDropState {
    hovered: bool,
    standby: bool,
    payload: Option<u64>,
}

impl FileDropState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn is_hovered(&self) -> bool {
        self.hovered
    }

    #[must_use]
    pub const fn is_standby(&self) -> bool {
        self.standby
    }

    #[must_use]
    pub fn payload(&self) -> Option<u64> {
        self.payload
    }

    pub fn sync_global_drag_state(
        &mut self,
        desc: &FileDropDesc,
        global_drag: &GlobalDragState,
        blocked_by_modal: bool,
    ) -> bool {
        let next_standby = if desc.disabled
            || blocked_by_modal
            || !global_drag.allows_data_drop_guidance()
        {
            false
        } else {
            global_drag
                .payload()
                .is_some_and(|summary| desc.evaluate_drag_acceptance(summary).allows_standby())
        };
        let changed = self.standby != next_standby;
        self.standby = next_standby;
        changed
    }

    pub fn drag_over(
        &mut self,
        node: u64,
        desc: &FileDropDesc,
        over: &DragOver,
        arena: &PayloadArena,
    ) -> bool {
        let over_us = !desc.disabled
            && over
                .target
                .map(|target| u64::from(target.0))
                .is_some_and(|target| target == node)
            && desc.rect.contains_point(over.position);
        let compatible = arena
            .get(over.payload_id)
            .is_some_and(|payload| !payload.is_empty());
        let hovered = over_us && compatible;
        let payload = hovered.then_some(over.payload_id);
        let changed = self.hovered != hovered || self.payload != payload;
        self.hovered = hovered;
        self.payload = payload;
        changed
    }

    pub fn drop_files(
        &mut self,
        desc: &FileDropDesc,
        over: &DragOver,
        arena: &PayloadArena,
    ) -> Option<Vec<PathBuf>> {
        let accepted = self.hovered && self.payload == Some(over.payload_id);
        self.leave();
        if !accepted {
            return None;
        }
        let mut paths = arena.get(over.payload_id)?.paths.clone();
        if paths.is_empty() {
            return None;
        }
        if !desc.accept_multiple {
            paths.truncate(1);
        }
        Some(paths)
    }

    pub fn leave(&mut self) -> bool {
        let changed = self.hovered || self.payload.is_some();
        self.hovered = false;
        self.payload = None;
        changed
    }

    pub fn negotiate_with_guard(
        &mut self,
        desc: &FileDropDesc,
        payload: &DragPayload,
        ctx: &DropContext,
        guard: &mut DragGuardSession,
        now_ms: u64,
    ) -> DropResponse {
        let point = Vec2::new(ctx.pointer[0], ctx.pointer[1]);
        if !desc.rect.contains_point(point) {
            self.hovered = false;
            guard.update_hover(None, &DropResponse::Ignore, now_ms);
            return DropResponse::Ignore;
        }
        let response = negotiate_drop_target(desc, payload, ctx);
        self.hovered = matches!(response, DropResponse::Accept { .. });
        guard.update_hover(Some(desc.target_id), &response, now_ms);
        response
    }

    #[must_use]
    pub fn commit_with_grant(
        &mut self,
        desc: &FileDropDesc,
        payload: &DragPayload,
        grant: &DropCommitGrant,
    ) -> Option<Vec<PathBuf>> {
        self.leave();
        if desc.disabled || grant.target_id() != desc.target_id {
            return None;
        }
        let files = payload.files()?;
        if files.is_empty() || (!desc.accept_multiple && files.len() > 1) {
            return None;
        }
        Some(files.to_vec())
    }
}

fn dash_rect(rect: Rect, mut out: impl FnMut(Rect, PrimType)) {
    let step = DROP_DASH + DROP_GAP;
    let mut x = rect.origin.x;
    while x < rect.max().x {
        let width = DROP_DASH.min(rect.max().x - x);
        out(Rect::new(x, rect.origin.y, width, 1.0), PrimType::Line);
        out(Rect::new(x, rect.max().y - 1.0, width, 1.0), PrimType::Line);
        x += step;
    }
    let mut y = rect.origin.y;
    while y < rect.max().y {
        let height = DROP_DASH.min(rect.max().y - y);
        out(Rect::new(rect.origin.x, y, 1.0, height), PrimType::Line);
        out(
            Rect::new(rect.max().x - 1.0, y, 1.0, height),
            PrimType::Line,
        );
        y += step;
    }
}

#[must_use]
pub fn emit_file_drop(
    node: u64,
    desc: &FileDropDesc,
    state: &FileDropState,
    control: ControlState,
    glyphs: &mut [GlyphQuad],
) -> WidgetOutput {
    let rect = desc.rect;
    let mut primitives = Vec::new();
    let mut payloads = Vec::with_capacity(glyphs.len());

    let accept = state.hovered;
    let standby = !accept && state.standby;
    let fill = if control.disabled {
        Token::CONTROL_DISABLED_BG
    } else if accept {
        Token::PRIMARY_SOFT
    } else if standby || control.phase == crate::PointerPhase::Hovered {
        Token::HOVER
    } else {
        Token::SURFACE_SUNKEN
    };
    primitives.push(surface(rect, DROP_RADIUS, fill, desc.z));

    let inner = rect.inflate(-DROP_INSET);
    let mark = if control.disabled {
        Token::CONTROL_DISABLED_BORDER
    } else if accept || standby || control.focused {
        Token::PRIMARY
    } else {
        Token::CONTROL_STROKE
    };
    dash_rect(inner, |dash, kind| {
        primitives.push(instance(
            dash,
            [0.0; 4],
            mark,
            Token::NONE,
            0.0,
            0.0,
            kind,
            SubElement::Content,
            desc.z,
        ));
    });

    let cx = rect.center().x;
    let cy = rect.center().y - 6.0;
    for (dx, width) in [(-8.0, 16.0), (-5.0, 1.0)] {
        primitives.push(instance(
            Rect::new(cx + dx, cy, width, 1.5),
            [0.0; 4],
            mark,
            Token::NONE,
            0.0,
            0.0,
            PrimType::Line,
            SubElement::Content,
            desc.z,
        ));
    }
    primitives.push(surface(
        Rect::new(cx - 5.0, cy + 5.0, 10.0, 8.0),
        2.0,
        mark,
        desc.z,
    ));

    emit_glyphs(
        glyphs,
        if control.disabled {
            Token::TEXT_DISABLED
        } else if accept || standby {
            Token::PRIMARY
        } else {
            Token::TEXT_SECONDARY
        },
        desc.z,
        &mut primitives,
        &mut payloads,
    );

    let focus_visual = (control.focus_visible)
        .then(|| crate::FocusVisualSpec::standard(rect, DROP_RADIUS));

    let hit = (!control.disabled).then(|| {
        HitRegion::new(node, CONTROL_LAYER, u32::from(desc.z), rect)
            .with_shape(Shape::Rounded {
                radii: [DROP_RADIUS; 4],
                corner_n: 2.0,
            })
            .with_cursor(CursorKind::Pointer)
    });
    let mut a11y = A11yNode::new(Role::Group, desc.label.clone(), rect)
        .clickable()
        .disabled(control.disabled);
    a11y.description = desc.hint.clone();

    WidgetOutput {
        primitives,
        payloads,
        hit,
        a11y: Some(a11y),
        focusable: !control.disabled,
        focus_visual,
        ..Default::default()
    }
}

#[must_use]
pub fn drop_point(rect: Rect) -> Vec2 {
    rect.center()
}

impl UiWidget for FileDropDesc {
    type State = FileDropState;

    const FOCUS_CONTRACT: crate::ergonomics::FocusContract =
        crate::ergonomics::FocusContract::LeafAction { activation: unbound_input::ActivationPolicy::Button };

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        _event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        WidgetReduceOutcome::default()
    }

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(self.rect.width().max(180.0), self.rect.height().max(80.0))
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        state: &Self::State,
        text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut laid_out = self.clone();
        laid_out.rect = rect;
        let text = if !self.hint.is_empty() {
            self.hint.as_str()
        } else {
            self.label.as_str()
        };
        let mut glyphs = if text.is_empty() {
            Vec::new()
        } else {
            let text_rect = Rect::new(
                rect.origin.x + DROP_INSET,
                rect.center().y + 12.0,
                (rect.size.x - DROP_INSET * 2.0).max(0.0),
                20.0,
            );
            text_ctx.shape_line(text, text_rect, 13.0, 400, AlignX::Center, AlignY::Middle)
        };
        emit_file_drop(node, &laid_out, state, control, &mut glyphs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use unbound_abi::desc::RawNodeId;
    use unbound_input::DragPayload;

    fn desc() -> FileDropDesc {
        FileDropDesc::new(Rect::new(0.0, 0.0, 200.0, 100.0))
    }

    fn over(node: u64, payload_id: u64, position: Vec2) -> DragOver {
        DragOver {
            position,
            target: Some(RawNodeId(u32::try_from(node).expect("test node fits"))),
            payload_id,
        }
    }

    #[test]
    fn hovering_requires_the_zone_to_be_the_hit_target() {
        let desc = desc();
        let mut arena = PayloadArena::new();
        let id = arena.insert(DragPayload::files(vec![PathBuf::from("a.txt")]));
        let mut state = FileDropState::new();

        assert!(!state.drag_over(1, &desc, &over(2, id, Vec2::new(50.0, 50.0)), &arena));
        assert!(!state.is_hovered());
        assert!(state.drag_over(1, &desc, &over(1, id, Vec2::new(50.0, 50.0)), &arena));
        assert!(state.is_hovered());
        assert_eq!(state.payload(), Some(id));
    }

    #[test]
    fn a_position_outside_the_rect_is_rejected() {
        let desc = desc();
        let mut arena = PayloadArena::new();
        let id = arena.insert(DragPayload::files(vec![PathBuf::from("a.txt")]));
        let mut state = FileDropState::new();
        assert!(!state.drag_over(1, &desc, &over(1, id, Vec2::new(500.0, 50.0)), &arena));
        assert!(!state.is_hovered());
    }

    #[test]
    fn an_empty_payload_never_lights_the_zone() {
        let desc = desc();
        let arena = PayloadArena::new();
        let mut state = FileDropState::new();
        assert!(!state.drag_over(1, &desc, &over(1, 99, Vec2::new(10.0, 10.0)), &arena));
    }

    #[test]
    fn dropping_delivers_the_paths_and_clears_the_hover() {
        let desc = desc();
        let mut arena = PayloadArena::new();
        let id = arena.insert(DragPayload::files(vec![
            PathBuf::from("a.txt"),
            PathBuf::from("b.txt"),
        ]));
        let mut state = FileDropState::new();
        let drag = over(1, id, Vec2::new(20.0, 20.0));
        state.drag_over(1, &desc, &drag, &arena);
        assert_eq!(
            state.drop_files(&desc, &drag, &arena),
            Some(vec![PathBuf::from("a.txt"), PathBuf::from("b.txt")])
        );
        assert!(!state.is_hovered());
    }

    #[test]
    fn a_single_file_zone_truncates_the_drop() {
        let mut desc = desc();
        desc.accept_multiple = false;
        let mut arena = PayloadArena::new();
        let id = arena.insert(DragPayload::files(vec![
            PathBuf::from("a.txt"),
            PathBuf::from("b.txt"),
        ]));
        let mut state = FileDropState::new();
        let drag = over(1, id, Vec2::new(20.0, 20.0));
        state.drag_over(1, &desc, &drag, &arena);
        assert_eq!(
            state.drop_files(&desc, &drag, &arena),
            Some(vec![PathBuf::from("a.txt")])
        );
    }

    #[test]
    fn dropping_without_a_hover_delivers_nothing() {
        let desc = desc();
        let mut arena = PayloadArena::new();
        let id = arena.insert(DragPayload::files(vec![PathBuf::from("a.txt")]));
        let mut state = FileDropState::new();
        assert_eq!(
            state.drop_files(&desc, &over(1, id, Vec2::new(20.0, 20.0)), &arena),
            None
        );
    }

    #[test]
    fn leaving_clears_the_state_once() {
        let desc = desc();
        let mut arena = PayloadArena::new();
        let id = arena.insert(DragPayload::files(vec![PathBuf::from("a.txt")]));
        let mut state = FileDropState::new();
        state.drag_over(1, &desc, &over(1, id, Vec2::new(20.0, 20.0)), &arena);
        assert!(state.leave());
        assert!(!state.leave());
    }

    #[test]
    fn the_emitter_reports_a_pointer_cursor_and_the_hint() {
        let desc = desc();
        let state = FileDropState::new();
        let output = emit_file_drop(4, &desc, &state, ControlState::default(), &mut []);
        let a11y = output.a11y.expect("reachable");
        assert_eq!(a11y.role, Role::Group);
        assert_eq!(
            output.hit.as_ref().map(|hit| hit.cursor),
            Some(Some(CursorKind::Pointer))
        );
        assert!(output.primitives.len() > 20, "dashed outline is emitted");
    }

    #[test]
    fn stable_shape_across_states() {
        let desc = desc();
        let mut counts = Vec::new();
        for drag_hovered in [false, true] {
            let mut state = FileDropState::new();
            state.hovered = drag_hovered;
            for phase in [
                crate::PointerPhase::Idle,
                crate::PointerPhase::Hovered,
                crate::PointerPhase::Pressed,
            ] {
                for focused in [false, true] {
                    for disabled in [false, true] {
                        for selected in [false, true] {
                            let control = ControlState {
                                phase,
                                focused,
                                focus_visible: focused,
                                disabled,
                                selected,
                            };
                            let output = emit_file_drop(4, &desc, &state, control, &mut []);
                            counts.push(output.primitives.len());
                        }
                    }
                }
            }
        }
        assert!(
            counts.windows(2).all(|pair| pair[0] == pair[1]),
            "{counts:?}"
        );
    }

    #[test]
    fn global_drag_state_drives_standby_highlight_with_semantic_filter_and_isolation() {
        use unbound_workspace::{
            ActiveDragKind, DragGuardPhase, DragPathEntry, NodeId, SlotId, WindowId,
        };

        let mut single_desc = desc();
        single_desc.accept_multiple = false;
        let multi_desc = desc();
        let mut state = FileDropState::new();

        let make_drag = |payload: DragPayloadSummary, phase: DragGuardPhase| GlobalDragState {
            kind: ActiveDragKind::DataDrag {
                source_window: Some(WindowId::new(0)),
                is_external: false,
            },
            generation: 1,
            payload: Some(payload),
            guard_phase: phase,
            ..GlobalDragState::new()
        };

        let single_file = make_drag(
            DragPayloadSummary::from_files([DragPathEntry::file(r"Z:\a.png")]),
            DragGuardPhase::Arming,
        );
        assert!(state.sync_global_drag_state(&single_desc, &single_file, false));
        assert!(state.is_standby());
        let idle_out = emit_file_drop(4, &single_desc, &FileDropState::new(), ControlState::default(), &mut []);
        let standby_out = emit_file_drop(4, &single_desc, &state, ControlState::default(), &mut []);
        assert_eq!(idle_out.primitives.len(), standby_out.primitives.len());
        assert_eq!(standby_out.primitives[0].fill_token_or_uv, u32::from(Token::HOVER.raw()));
        assert_eq!(standby_out.primitives[1].fill_token_or_uv, u32::from(Token::PRIMARY.raw()));

        let pending_drag = make_drag(
            DragPayloadSummary::from_files([DragPathEntry::unknown(r"Z:\pending")])
                .with_probe_pending(true),
            DragGuardPhase::Armed,
        );
        assert_eq!(
            single_desc.evaluate_drag_acceptance(pending_drag.payload().unwrap()),
            DropAcceptance::Optimistic
        );
        state.sync_global_drag_state(&single_desc, &pending_drag, false);
        assert!(state.is_standby());

        let multi_files = make_drag(
            DragPayloadSummary::from_files([
                DragPathEntry::file(r"Z:\a.png"),
                DragPathEntry::file(r"Z:\b.png"),
            ]),
            DragGuardPhase::Armed,
        );
        assert!(state.sync_global_drag_state(&single_desc, &multi_files, false));
        assert!(!state.is_standby());
        assert!(state.sync_global_drag_state(&multi_desc, &multi_files, false));
        assert!(state.is_standby());

        let custom_drag = make_drag(
            DragPayloadSummary::new().with_custom_namespace("app.asset/material"),
            DragGuardPhase::Armed,
        );
        assert!(state.sync_global_drag_state(&multi_desc, &custom_drag, false));
        assert!(!state.is_standby());
        state.sync_global_drag_state(&multi_desc, &single_file, true);
        assert!(!state.is_standby());

        for non_data_kind in [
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
            let non_data = GlobalDragState {
                kind: non_data_kind,
                payload: Some(DragPayloadSummary::from_files([DragPathEntry::file(
                    r"Z:\a.png",
                )])),
                ..GlobalDragState::new()
            };
            state.sync_global_drag_state(&multi_desc, &non_data, false);
            assert!(!state.is_standby());
        }
    }
}
