//! 文件拖放区（FileDropZone）：操作系统拖拽反馈与路径传递。
//!
//! 引擎从不关心文件来自何处。操作系统拖拽以携带 [`PayloadArena`] 载荷 ID 的 [`DragOver`] 形式到达；
//! 本控件仅回答两个问题——“指针是否悬停在我上方”以及“我收到了哪些路径”——
//! 因此从资源管理器拖入的文件与在应用内部拖拽的文件走完全相同的路径。
//!
//! 路径以 `Vec<PathBuf>` 跨越控件边界，而非作为动作载荷：
//! 一次拖放一百个文件也不会占用撤销历史。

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

/// 虚线轮廓的内边距。
pub const DROP_INSET: f32 = 8.0;
/// 单段虚线长度。
pub const DROP_DASH: f32 = 10.0;
/// 虚线之间的间隔。
pub const DROP_GAP: f32 = 7.0;
/// 拖放区圆角半径。
///
/// 对齐 WinUI `OverlayCornerRadius = 8`：拖放区是容器级浮层表面，
/// 与已校准的卡片容器同档。
pub const DROP_RADIUS: f32 = 8.0;

/// 文件拖放区的纯描述符。
#[derive(Clone, Debug, PartialEq)]
pub struct FileDropDesc {
    /// 区域矩形。
    pub rect: Rect,
    /// 无障碍标签。
    pub label: String,
    /// 区域内显示的提示文案。
    pub hint: String,
    /// 是否允许单次拖放多个文件。
    pub accept_multiple: bool,
    /// 区域是否禁用交互。
    pub disabled: bool,
    /// 绘制顺序键。
    pub z: u16,
    /// 投放目标稳定标识（用于 [`DragGuardSession`] 切换防抖与自落判定）。
    pub target_id: DropTargetId,
    /// 落点风险与安全分级（默认 [`DropSafetyClass::Reversible`]）。
    pub safety: DropSafetyClass,
}

impl FileDropDesc {
    /// 创建可接收多个文件的拖放区。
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

    /// 指定投放目标稳定标识。
    #[must_use]
    pub const fn with_target_id(mut self, target_id: DropTargetId) -> Self {
        self.target_id = target_id;
        self
    }

    /// 指定投放区安全分级（如回收站或覆盖区设为 [`DropSafetyClass::Destructive`]）。
    #[must_use]
    pub const fn with_safety(mut self, safety: DropSafetyClass) -> Self {
        self.safety = safety;
        self
    }

    /// 基于统一只读 [`DragPayloadSummary`] 判定当前文件拖放区对载荷的语义兼容性（零磁盘 I/O）。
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

/// 拖放区的实时状态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileDropState {
    hovered: bool,
    standby: bool,
    payload: Option<u64>,
}

impl FileDropState {
    /// 闲置状态的拖放区。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 是否有兼容的拖拽悬停在区域上方。
    #[must_use]
    pub fn is_hovered(&self) -> bool {
        self.hovered
    }

    /// 是否处于全局兼容数据拖拽触发的阶段 1 主动引导高亮态。
    #[must_use]
    pub const fn is_standby(&self) -> bool {
        self.standby
    }

    /// 当前悬停的载荷（若有）。
    #[must_use]
    pub fn payload(&self) -> Option<u64> {
        self.payload
    }

    /// 消费单一事实源 [`GlobalDragState`] 同步阶段 1 主动引导高亮态（零磁盘 I/O）。
    ///
    /// - 仅当全局处于 `ActiveDragKind::DataDrag`（含 `DragGuardPhase::Arming`）且未被模态阻断、
    ///   且载荷满足 `Compatible` / `Optimistic` 时自动亮起引导高亮态；
    /// - 已知不兼容或非 `DataDrag`（标签/窗口/分屏/框选/重排）期间强制保持静默；
    /// - 返回引导高亮态是否发生变化。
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

    /// 根据操作系统拖拽更新悬停状态。
    ///
    /// 返回区域视觉状态是否发生变化。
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

    /// 完成拖拽，返回待传递的文件列表。
    ///
    /// 单文件区域会截断列表而非拒绝拖放：第一条路径是用户最先抓取的文件，这是最符合直觉的选择。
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

    /// 拖拽已离开区域或窗口。
    pub fn leave(&mut self) -> bool {
        let changed = self.hovered || self.payload.is_some();
        self.hovered = false;
        self.payload = None;
        changed
    }

    /// 通过统一 [`DropTarget`] 协议与 [`DragGuardSession`] 执行防误触投放协商，并同步更新悬停态。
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

    /// 凭 [`DragGuardSession::evaluate_release`] 签发的 [`DropCommitGrant`] 执行受门禁保护的文件提交。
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

/// 使用线段图元绘制的虚线矩形。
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

/// 发射区域框架、虚线轮廓与语义节点。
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

    // 接受态（携带兼容载荷的拖拽悬停）点亮 `PRIMARY_SOFT`；
    // 全局数据拖拽阶段 1 引导态（`state.standby`）抬升至 `HOVER` 并点亮强调色虚线边框与文案。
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
    // 默认描边对齐 WinUI `ControlStrokeColorDefault`（CONTROL_STROKE），接受态/引导态/聚焦态转强调色。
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

    // 简单的“托盘”图标：两段描边加一个圆点，无需字体。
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

/// 拖拽悬停的点坐标，供测试与应用命中测试使用。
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

        // 1. Arming 态单文件拖拽：兼容立即亮起 standby，虚线描边切为 PRIMARY 且图元数恒定。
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

        // 2. OS 异步探测未完成前（Optimistic）自动亮起引导高亮态。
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

        // 3. 多选对单文件 FileDrop 已知不兼容保持静默，对多文件 FileDrop 兼容亮起。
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

        // 4. 非文件载荷与模态阻断保持静默。
        let custom_drag = make_drag(
            DragPayloadSummary::new().with_custom_namespace("app.asset/material"),
            DragGuardPhase::Armed,
        );
        assert!(state.sync_global_drag_state(&multi_desc, &custom_drag, false));
        assert!(!state.is_standby());
        state.sync_global_drag_state(&multi_desc, &single_file, true);
        assert!(!state.is_standby());

        // 5. 非 DataDrag（TabDrag / WindowDrag / SplitResizeDrag / MarqueeSelect / ItemReorder）绝对静默。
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
