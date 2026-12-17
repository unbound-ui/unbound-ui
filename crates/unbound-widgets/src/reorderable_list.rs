//! 正交可重排卡片容器原语、抓手槽位与稳定业务 ID 键盘排序（ADR-0122）。
//!
//! 本模块提供完全独立于基础展示/设置卡片描述符（`CardDesc`、`SettingsCardDesc`、`SettingsExpanderDesc`）的
//! 重排状态机与视觉/输入原语：
//! 1. **左侧图标槽位复用**：[`ReorderHandleSlotWidget`] 复用 `dx = 17px`、`24×20px` 图标槽，
//!    无图标卡片默认低对比常驻六点抓手（`FluentIcon::DragHandle`）并在悬停/聚焦提亮，
//!    带图标卡片在悬停/聚焦/抓起时平滑切换为抓手，始终死守 `59px` 正文左基线与 `3px` 卡距；
//! 2. **顶层 Overlay 紧凑幽灵条与 `2px` 强调色插入线**：[`ReorderGhostBarWidget`] 与
//!    [`ReorderInsertionLineWidget`] 配合顶层浮层渲染，拖起展开卡时保留编辑草稿并逃逸 `NodeFlags::CLIP`；
//! 3. **统一快捷键管线与稳定业务 ID 跟焦**：通过 `"ReorderableItem"` 上下文响应
//!    `WidgetInputEvent::Command`（`REORDER_MOVE_UP/DOWN/TOP/BOTTOM`）以及抓手 `Space` 拾放，
//!    焦点与键位始终锚定稳定业务 ID，重排后自动跟焦、触发 `BringIntoView` 并输出 `LiveRegion` 播报。

use accesskit::{Live, Role};
use unbound_a11y::{A11yAction, A11yActions, A11yNode};
use unbound_gpu::{GpuPrimitiveInstance, PrimFlags, PrimType, SubElement};
use unbound_icons::FluentIcon;
use unbound_input::commands::{builtin_commands, builtin_contexts};
use unbound_input::{FocusId, FocusNode, HitRegion, KeyName};
use unbound_math::{Rect, Vec2};
use unbound_theme::Token;

use crate::ergonomics::{
    TextCtx, UiWidget, WidgetInputEvent, WidgetIntent, WidgetReduceCtx, WidgetReduceOutcome,
};
use crate::icon_renderer::IconDrawCommand;
use crate::primitive;
use crate::settings_card::{SettingsIconSlot, emit_settings_icon_slot};
use crate::shell::{WidgetIcon, icon_motion_m1_dense, push_widget_icon_command_with_motion_and_opacity, push_widget_icon_command_with_opacity};
use crate::{ControlState, FocusEmit, PointerPhase, WidgetOutput};

/// 抓手复用的左侧图标槽位起始水平缩进（`dx = 17px`，对齐 Win11 设置卡片规范）。
pub const REORDER_HANDLE_INSET_X: f32 = 17.0;
/// 抓手槽位宽度（`24px`，与 `SETTINGS_ROW_ICON_SLOT_WIDTH` 严格一致）。
pub const REORDER_HANDLE_SLOT_WIDTH: f32 = 24.0;
/// 抓手槽位高度（`20px`，与 `SETTINGS_ROW_ICON_SLOT_HEIGHT` 严格一致）。
pub const REORDER_HANDLE_SLOT_HEIGHT: f32 = 20.0;
/// 抓手槽位与正文之间的水平间距（`18px`，与 `SETTINGS_ROW_ICON_GAP` 严格一致）。
pub const REORDER_HANDLE_ICON_GAP: f32 = 18.0;
/// 复用抓手槽位后守住的正文左基线（`17 + 24 + 18 = 59px`）。
pub const REORDER_TEXT_BASELINE_X: f32 =
    REORDER_HANDLE_INSET_X + REORDER_HANDLE_SLOT_WIDTH + REORDER_HANDLE_ICON_GAP;
/// 同节可重排卡片之间的外框间距（`3px`，叠双边 `1px` 描边形成 `5px` 视觉缝隙）。
pub const REORDER_CARD_STACK_GAP: f32 = 3.0;
/// 拖拽落点强调色插入线厚度（`2px`）。
pub const REORDER_INSERTION_LINE_HEIGHT: f32 = 2.0;
/// 指针按住抓手进入拖拽态的最小位移阈值（逻辑像素）。
pub use crate::reorder::REORDER_DRAG_THRESHOLD_DP;
/// 顶层 Overlay 紧凑幽灵条固定高度（逻辑像素）。
pub const REORDER_GHOST_BAR_HEIGHT: f32 = 44.0;
/// 顶层 Overlay 紧凑幽灵条圆角半径（与 Win11 卡片 `4px` 圆角一致）。
pub const REORDER_GHOST_BAR_RADIUS: f32 = 4.0;
/// 顶层 Overlay 紧凑幽灵条最大宽度（逻辑像素）。
pub const REORDER_GHOST_BAR_MAX_WIDTH: f32 = 420.0;
/// 无图标卡片在静息态下六点抓手的低对比不透明度。
pub const REORDER_HANDLE_REST_OPACITY: f32 = 0.45;
/// 抓手在悬停、聚焦或抓起态下的完整不透明度。
pub const REORDER_HANDLE_ACTIVE_OPACITY: f32 = 1.0;

/// 键盘重排方向。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReorderDirection {
    /// 上移一位（默认 `Ctrl+Shift+Up`）。
    Up,
    /// 下移一位（默认 `Ctrl+Shift+Down`）。
    Down,
    /// 移至列表顶部（默认 `Ctrl+Shift+Home`）。
    Top,
    /// 移至列表底部（默认 `Ctrl+Shift+End`）。
    Bottom,
}

impl ReorderDirection {
    /// 将内置重排命令 ID 解析为对应方向。
    #[must_use]
    pub fn from_command_id(cmd_id: &str) -> Option<Self> {
        match cmd_id {
            builtin_commands::REORDER_MOVE_UP => Some(Self::Up),
            builtin_commands::REORDER_MOVE_DOWN => Some(Self::Down),
            builtin_commands::REORDER_MOVE_TOP => Some(Self::Top),
            builtin_commands::REORDER_MOVE_BOTTOM => Some(Self::Bottom),
            _ => None,
        }
    }

    /// 供确定性意图子键派生使用的稳定判别码。
    #[must_use]
    pub const fn tag(self) -> u64 {
        match self {
            Self::Up => 1,
            Self::Down => 2,
            Self::Top => 3,
            Self::Bottom => 4,
        }
    }
}

/// 将字符串业务标识（例如规则 ID / UUID）映射为非零、与列表索引无关的稳定 `u64` 标识（FNV-1a 64-bit）。
#[must_use]
pub fn stable_reorder_item_id(business_id: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in business_id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    if hash == 0 { 1 } else { hash }
}

/// 混合两个 64 位键值以生成确定性子键（SplitMix64 混合步，确保结果非零）。
#[inline]
#[must_use]
fn mix_reorder_key(base: u64, salt: u64) -> u64 {
    let mut z = base
        .wrapping_add(salt.wrapping_mul(0x9e37_79b9_7f4a_7c15))
        .wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    let out = z ^ (z >> 31);
    if out == 0 { 1 } else { out }
}

/// 派生条目的 `"ReorderableItem"` 焦点作用域稳定键（仅依赖 `list_key` 与 `item_id`，绝不依赖索引）。
#[must_use]
pub fn reorder_item_scope_key(list_key: u64, item_id: u64) -> u64 {
    mix_reorder_key(mix_reorder_key(list_key, item_id), 0x2e02_0001)
}

/// 派生条目左侧六点抓手槽位的稳定焦点/命中键（仅依赖 `list_key` 与 `item_id`，绝不依赖索引）。
#[must_use]
pub fn reorder_handle_key(list_key: u64, item_id: u64) -> u64 {
    mix_reorder_key(mix_reorder_key(list_key, item_id), 0x2e02_0002)
}

/// 派生条目外层包装容器的稳定键（用于布局矩形查询与插入线计算）。
#[must_use]
pub fn reorder_item_wrapper_key(list_key: u64, item_id: u64) -> u64 {
    mix_reorder_key(mix_reorder_key(list_key, item_id), 0x2e02_0003)
}

/// 派生由 `ReorderHandleSlotWidget` 消费 `WidgetInputEvent::Command` 后桥接至应用的确定性命令意图子键。
#[must_use]
pub fn reorder_command_intent_key(list_key: u64, item_id: u64, dir: ReorderDirection) -> u64 {
    mix_reorder_key(mix_reorder_key(list_key, item_id), 0x2e02_0100 | dir.tag())
}

/// 派生抓手 `Space` 拾起/放下切换意图子键。
#[must_use]
pub fn reorder_grab_toggle_key(list_key: u64, item_id: u64) -> u64 {
    mix_reorder_key(mix_reorder_key(list_key, item_id), 0x2e02_0201)
}

/// 派生抓手键盘拾起状态下按 `Escape` 取消并回滚的意图子键。
#[must_use]
pub fn reorder_grab_cancel_key(list_key: u64, item_id: u64) -> u64 {
    mix_reorder_key(mix_reorder_key(list_key, item_id), 0x2e02_0202)
}

/// 派生列表级无障碍 `LiveRegion` 位置播报节点的稳定键。
#[must_use]
pub fn reorder_live_region_key(list_key: u64) -> u64 {
    mix_reorder_key(list_key, 0x2e02_0301)
}

/// 派生顶层 Overlay 紧凑幽灵条的稳定键。
#[must_use]
pub fn reorder_ghost_overlay_key(list_key: u64) -> u64 {
    mix_reorder_key(list_key, 0x2e02_0302)
}

/// 派生 `2px` 强调色插入线的稳定键。
#[must_use]
pub fn reorder_insertion_line_key(list_key: u64) -> u64 {
    mix_reorder_key(list_key, 0x2e02_0303)
}

/// 单次已提交的重排位移描述。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReorderMove {
    /// 被移动条目的稳定业务 ID。
    pub item_id: u64,
    /// 移动前在有序列表中的 0-based 索引。
    pub from_index: usize,
    /// 移动后在有序列表中的 0-based 索引。
    pub to_index: usize,
}

impl ReorderMove {
    /// 将本次位移直接应用到切片或 `Vec`（安全越界保护）。
    pub fn apply_to<T>(self, items: &mut Vec<T>) -> bool {
        if self.from_index >= items.len()
            || self.to_index >= items.len()
            || self.from_index == self.to_index
        {
            return false;
        }
        let item = items.remove(self.from_index);
        items.insert(self.to_index, item);
        true
    }
}

/// 活跃的可重排卡片指针拖拽状态（底层统一委托给 [`crate::reorder::ReorderDragSession`]）。
#[derive(Clone, Debug, PartialEq)]
pub struct ReorderableCardDrag {
    /// 被拖拽条目的稳定业务 ID。
    pub item_id: u64,
    /// 起拖时的原始 0-based 索引（用于取消回滚验证）。
    pub origin_index: usize,
    /// 当前预览的目标 0-based 索引（`0..items.len()`）。
    pub target_index: usize,
    /// 插入线所处的槽位边界索引（`0..=items.len()`，用于精确绘制 `2px` 插入线）。
    pub insertion_slot: usize,
    /// 按下抓手时的初始指针坐标。
    pub press_origin: Vec2,
    /// 当前指针坐标（用于定位顶层 Overlay 紧凑幽灵条）。
    pub pointer_pos: Vec2,
    /// 是否已越过统一 [`REORDER_DRAG_THRESHOLD_DP`] 正式激活拖拽。
    pub active: bool,
    /// 紧凑幽灵条显示的标题文案。
    pub ghost_title: String,
    /// 起拖前该条目是否处于展开态（展开草稿在原状态中保留不丢失）。
    pub was_expanded: bool,
    /// 统一防误触重排会话（`DragGuardProfile::LayoutReorder`）。
    pub session: crate::reorder::ReorderDragSession,
}

/// 抓手 `Space` 键盘拾放会话状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReorderKeyboardGrab {
    /// 已拾起条目的稳定业务 ID。
    pub item_id: u64,
    /// 拾起时的原始 0-based 索引（按 `Escape` 可无损回滚）。
    pub origin_index: usize,
}

/// 可重排状态机的单次归约产出。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReorderOutcome {
    /// 本次输入是否被重排容器消费。
    pub consumed: bool,
    /// 若本次操作提交了顺序变更，则携带精确的 `(item_id, from_index, to_index)`。
    pub moved: Option<ReorderMove>,
    /// 操作后需要锚定跟焦的稳定业务 ID。
    pub focus_item_id: Option<u64>,
    /// 是否需要触发 `BringIntoView` 自动滚入视口。
    pub bring_into_view: bool,
    /// 无障碍 `LiveRegion` 位置变更播报文案（英文，供 AccessKit `Live::Polite` 发布）。
    pub live_announcement: Option<String>,
    /// 若越过起拖阈值进入拖拽态，请求获取 `ActiveDragKind::ItemReorder` 锁。
    pub begin_drag_item: Option<u64>,
    /// 若指针释放结束拖拽态，请求正常释放 `ActiveDragKind::ItemReorder` 锁。
    pub finish_drag_item: Option<u64>,
    /// 若拖拽被取消/回滚，请求取消 `ActiveDragKind::ItemReorder` 锁。
    pub cancel_drag: bool,
}

/// 非泛型可重排列表控制器：管理指针拖拽、键盘命令、`Space` 拾放、`LiveRegion` 播报与跟焦状态。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReorderableListController {
    /// 当前指针拖拽会话（按下抓手后创建，释放或取消后清除）。
    pub drag: Option<ReorderableCardDrag>,
    /// 当前抓手 `Space` 键盘拾放会话。
    pub keyboard_grab: Option<ReorderKeyboardGrab>,
    /// 最近一次无障碍 `LiveRegion` 位置播报文案。
    pub last_announcement: Option<String>,
    /// 单调递增播报序号，便于无障碍与测试区分连续同文案播报。
    pub announcement_seq: u64,
    /// 手动拖拽或键盘重排提交的单调递增修订号（用于 FLIP 同帧 `snap_baseline()` 0ms 瞬切）。
    pub reorder_commit_revision: u64,
}

impl ReorderableListController {
    /// 创建空闲的可重排控制器。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前是否正处于已激活的指针拖拽态（已越过 `5.0dp` 阈值）。
    #[must_use]
    pub fn is_dragging(&self) -> bool {
        self.drag.as_ref().is_some_and(|s| s.active)
    }

    /// 返回当前正在拖拽的稳定业务 ID（仅在越过起拖阈值后返回 `Some`）。
    #[must_use]
    pub fn active_drag_item_id(&self) -> Option<u64> {
        self.drag.as_ref().filter(|s| s.active).map(|s| s.item_id)
    }

    /// 返回当前被抓手 `Space` 拾起的稳定业务 ID。
    #[must_use]
    pub fn keyboard_grabbed_item_id(&self) -> Option<u64> {
        self.keyboard_grab.map(|g| g.item_id)
    }

    /// 判断指定稳定业务 ID 当前是否处于抓起态（活跃指针拖拽或键盘 `Space` 拾起）。
    #[must_use]
    pub fn is_item_grabbed(&self, item_id: u64) -> bool {
        self.active_drag_item_id() == Some(item_id)
            || self.keyboard_grabbed_item_id() == Some(item_id)
    }

    /// 返回手动指针拖拽或键盘重排提交的单调递增修订号（取消/回滚不递增）。
    #[must_use]
    pub const fn reorder_commit_revision(&self) -> u64 {
        self.reorder_commit_revision
    }

    /// 导出供声明式 FLIP 布局过渡消费的 ADR-0122 手动重排抑制信号。
    #[must_use]
    pub fn layout_transition_suppression(
        &self,
    ) -> crate::layout_transition::ReorderSuppressionSignal {
        crate::layout_transition::ReorderSuppressionSignal::from_reorderable_list(self)
    }

    /// 记录最近一条无障碍播报文案并递增序号。
    fn record_announcement(&mut self, text: String) -> String {
        self.announcement_seq = self.announcement_seq.saturating_add(1);
        self.last_announcement = Some(text.clone());
        text
    }

    /// 在指定条目的左侧六点抓手上按下主键时记录潜在拖拽起点（`now_ms = 0` 兼容入口）。
    pub fn begin_pointer_press(
        &mut self,
        item_id: u64,
        index: usize,
        pointer: Vec2,
        ghost_title: impl Into<String>,
        was_expanded: bool,
    ) {
        self.begin_pointer_press_at(item_id, index, pointer, ghost_title, was_expanded, 0);
    }

    /// 在指定条目的抓手上按下主键并以显式单调时间戳 `now_ms` 启动统一 `LayoutReorder` 守卫会话。
    pub fn begin_pointer_press_at(
        &mut self,
        item_id: u64,
        index: usize,
        pointer: Vec2,
        ghost_title: impl Into<String>,
        was_expanded: bool,
        now_ms: u64,
    ) {
        let mut session = crate::reorder::ReorderDragSession::new(crate::reorder::ReorderAxis::Vertical);
        session.begin_press_at(item_id.to_string(), pointer, now_ms);
        self.drag = Some(ReorderableCardDrag {
            item_id,
            origin_index: index,
            target_index: index,
            insertion_slot: index,
            press_origin: pointer,
            pointer_pos: pointer,
            active: false,
            ghost_title: ghost_title.into(),
            was_expanded,
            session,
        });
    }

    /// 指针移动时更新拖拽激活态、当前目标索引与插入线槽位（`now_ms = 0` 兼容入口）。
    ///
    /// `item_rects` 为当前有序条目列表的 `(stable_item_id, layout_rect)` 切片。
    pub fn update_pointer_move(
        &mut self,
        pointer: Vec2,
        item_rects: &[(u64, Rect)],
    ) -> ReorderOutcome {
        self.update_pointer_move_at(pointer, item_rects, 0)
    }

    /// 指针移动时以显式单调时间戳 `now_ms` 推进统一 `ReorderDragSession` 与插入槽位。
    pub fn update_pointer_move_at(
        &mut self,
        pointer: Vec2,
        item_rects: &[(u64, Rect)],
        now_ms: u64,
    ) -> ReorderOutcome {
        let Some(drag) = self.drag.as_mut() else {
            return ReorderOutcome::default();
        };
        drag.pointer_pos = pointer;
        let mut outcome = ReorderOutcome::default();
        let update = drag.session.update_pointer_at(pointer, now_ms);
        if !drag.active {
            if !matches!(
                update,
                crate::reorder::DragUpdate::StartedDragging | crate::reorder::DragUpdate::Dragging
            ) {
                return outcome;
            }
            drag.active = true;
            outcome.begin_drag_item = Some(drag.item_id);
        }

        outcome.consumed = true;
        if item_rects.is_empty() {
            return outcome;
        }

        // 按各卡片垂直中线确定插入槽位 `0..=len`，再换算为实际目标索引 `0..len`。
        let mut slot = item_rects.len();
        for (idx, (_, rect)) in item_rects.iter().enumerate() {
            let mid_y = rect.origin.y + rect.size.y * 0.5;
            if pointer.y < mid_y {
                slot = idx;
                break;
            }
        }
        drag.insertion_slot = slot;
        let max_idx = item_rects.len().saturating_sub(1);
        drag.target_index = if slot > drag.origin_index {
            slot.saturating_sub(1).min(max_idx)
        } else {
            slot.min(max_idx)
        };
        drag.session.set_drop_target(Some(crate::reorder::ReorderDropTarget::new(
            drag.target_index.to_string(),
            crate::reorder::DropPlacement::Before,
        )));
        outcome
    }

    /// 指针释放时结束拖拽会话（无时钟兼容入口，仍执行原点取消门控）。
    pub fn finish_pointer_release(&mut self, ordered_ids: &[u64]) -> ReorderOutcome {
        let min_intent_ms = self
            .drag
            .as_ref()
            .map_or(120, |d| d.session.guard_session().config().reorder_min_intent_ms());
        self.finish_pointer_release_at(ordered_ids, min_intent_ms)
    }

    /// 指针释放时以显式单调时间戳 `now_ms` 经统一守卫评估提交或取消。
    pub fn finish_pointer_release_at(
        &mut self,
        ordered_ids: &[u64],
        now_ms: u64,
    ) -> ReorderOutcome {
        let Some(mut drag) = self.drag.take() else {
            return ReorderOutcome::default();
        };
        if !drag.active {
            let _ = drag.session.cancel();
            return ReorderOutcome::default();
        }
        let finish = drag.session.finish_pointer_up_at(now_ms);
        let allowed_by_guard = matches!(
            finish,
            crate::reorder::DragFinish::Drop {
                target: Some(_),
                ..
            }
        );
        if !allowed_by_guard {
            let msg = format!("Reorder cancelled for {}", drag.ghost_title);
            let announcement = self.record_announcement(msg);
            return ReorderOutcome {
                consumed: true,
                focus_item_id: Some(drag.item_id),
                live_announcement: Some(announcement),
                cancel_drag: true,
                ..Default::default()
            };
        }
        let mut outcome = ReorderOutcome {
            consumed: true,
            focus_item_id: Some(drag.item_id),
            finish_drag_item: Some(drag.item_id),
            ..Default::default()
        };
        let total = ordered_ids.len();
        let current_index = ordered_ids
            .iter()
            .position(|&id| id == drag.item_id)
            .unwrap_or(drag.origin_index);
        let to_index = drag.target_index.min(total.saturating_sub(1));
        if total > 1 && current_index != to_index {
            self.reorder_commit_revision = self.reorder_commit_revision.saturating_add(1);
            outcome.moved = Some(ReorderMove {
                item_id: drag.item_id,
                from_index: current_index,
                to_index,
            });
            outcome.bring_into_view = true;
            let msg = format!(
                "Moved {} to position {} of {}",
                drag.ghost_title,
                to_index + 1,
                total
            );
            outcome.live_announcement = Some(self.record_announcement(msg));
        }
        outcome
    }

    /// 取消当前指针拖拽并无损回滚（原列表从未在拖拽途中被破坏性改写）。
    pub fn cancel_pointer_drag(&mut self) -> ReorderOutcome {
        let Some(mut drag) = self.drag.take() else {
            return ReorderOutcome::default();
        };
        let _ = drag.session.cancel();
        if !drag.active {
            return ReorderOutcome::default();
        }
        let msg = format!("Reorder cancelled for {}", drag.ghost_title);
        let announcement = self.record_announcement(msg);
        ReorderOutcome {
            consumed: true,
            focus_item_id: Some(drag.item_id),
            live_announcement: Some(announcement),
            cancel_drag: true,
            ..Default::default()
        }
    }

    /// 处理 `"ReorderableItem"` 上下文命中的统一重排命令（支持 `KeymapOverrides` 动态改键）。
    pub fn handle_command(
        &mut self,
        item_id: u64,
        item_label: &str,
        ordered_ids: &[u64],
        cmd_id: &str,
    ) -> ReorderOutcome {
        let Some(dir) = ReorderDirection::from_command_id(cmd_id) else {
            return ReorderOutcome::default();
        };
        self.move_in_direction(item_id, item_label, ordered_ids, dir)
    }

    /// 按指定方向移动稳定业务 ID 对应条目，返回跟焦、`BringIntoView` 与 `LiveRegion` 播报结果。
    pub fn move_in_direction(
        &mut self,
        item_id: u64,
        item_label: &str,
        ordered_ids: &[u64],
        dir: ReorderDirection,
    ) -> ReorderOutcome {
        let total = ordered_ids.len();
        let Some(from_index) = ordered_ids.iter().position(|&id| id == item_id) else {
            return ReorderOutcome::default();
        };
        if total == 0 {
            return ReorderOutcome::default();
        }
        let last = total.saturating_sub(1);
        let to_index = match dir {
            ReorderDirection::Up => from_index.saturating_sub(1),
            ReorderDirection::Down => (from_index + 1).min(last),
            ReorderDirection::Top => 0,
            ReorderDirection::Bottom => last,
        };
        if from_index == to_index {
            let msg = format!(
                "{item_label} is already at position {} of {total}",
                from_index + 1
            );
            let announcement = self.record_announcement(msg);
            return ReorderOutcome {
                consumed: true,
                focus_item_id: Some(item_id),
                bring_into_view: false,
                live_announcement: Some(announcement),
                ..Default::default()
            };
        }
        self.reorder_commit_revision = self.reorder_commit_revision.saturating_add(1);
        let msg = format!("Moved {item_label} to position {} of {total}", to_index + 1);
        let announcement = self.record_announcement(msg);
        ReorderOutcome {
            consumed: true,
            moved: Some(ReorderMove {
                item_id,
                from_index,
                to_index,
            }),
            focus_item_id: Some(item_id),
            bring_into_view: true,
            live_announcement: Some(announcement),
            ..Default::default()
        }
    }

    /// 切换抓手 `Space` 键盘拾起/放下模式。
    pub fn toggle_keyboard_grab(
        &mut self,
        item_id: u64,
        item_label: &str,
        ordered_ids: &[u64],
    ) -> ReorderOutcome {
        let total = ordered_ids.len();
        let Some(current_index) = ordered_ids.iter().position(|&id| id == item_id) else {
            return ReorderOutcome::default();
        };
        if let Some(grab) = self.keyboard_grab {
            if grab.item_id == item_id {
                self.keyboard_grab = None;
                let msg = format!(
                    "Dropped {item_label} at position {} of {total}",
                    current_index + 1
                );
                let announcement = self.record_announcement(msg);
                return ReorderOutcome {
                    consumed: true,
                    focus_item_id: Some(item_id),
                    bring_into_view: true,
                    live_announcement: Some(announcement),
                    ..Default::default()
                };
            }
        }
        self.keyboard_grab = Some(ReorderKeyboardGrab {
            item_id,
            origin_index: current_index,
        });
        let msg = format!(
            "Picked up {item_label} at position {} of {total}",
            current_index + 1
        );
        let announcement = self.record_announcement(msg);
        ReorderOutcome {
            consumed: true,
            focus_item_id: Some(item_id),
            bring_into_view: false,
            live_announcement: Some(announcement),
            ..Default::default()
        }
    }

    /// 取消抓手 `Space` 键盘拾起模式并回滚到拾起前的原始索引。
    pub fn cancel_keyboard_grab(
        &mut self,
        item_id: u64,
        item_label: &str,
        ordered_ids: &[u64],
    ) -> ReorderOutcome {
        let Some(grab) = self.keyboard_grab else {
            return ReorderOutcome::default();
        };
        if grab.item_id != item_id {
            return ReorderOutcome::default();
        }
        self.keyboard_grab = None;
        let total = ordered_ids.len();
        let current_index = ordered_ids
            .iter()
            .position(|&id| id == item_id)
            .unwrap_or(grab.origin_index);
        let target_index = grab.origin_index.min(total.saturating_sub(1));
        let moved = if total > 1 && current_index != target_index {
            Some(ReorderMove {
                item_id,
                from_index: current_index,
                to_index: target_index,
            })
        } else {
            None
        };
        let msg = format!(
            "Reorder cancelled, {item_label} returned to position {} of {total}",
            target_index + 1
        );
        let announcement = self.record_announcement(msg);
        ReorderOutcome {
            consumed: true,
            moved,
            focus_item_id: Some(item_id),
            bring_into_view: moved.is_some(),
            live_announcement: Some(announcement),
            ..Default::default()
        }
    }

    /// 在活跃指针拖拽态下计算 `2px` 强调色插入线的精确绝对矩形。
    #[must_use]
    pub fn insertion_line_rect(&self, list_rect: Rect, item_rects: &[(u64, Rect)]) -> Option<Rect> {
        let session = self.drag.as_ref().filter(|s| s.active)?;
        if item_rects.is_empty() {
            return None;
        }
        let slot = session.insertion_slot.min(item_rects.len());
        let y = if slot == 0 {
            item_rects[0].1.origin.y - REORDER_INSERTION_LINE_HEIGHT * 0.5
        } else if slot >= item_rects.len() {
            let last = item_rects[item_rects.len() - 1].1;
            last.origin.y + last.size.y - REORDER_INSERTION_LINE_HEIGHT * 0.5
        } else {
            let prev = item_rects[slot - 1].1;
            let next = item_rects[slot].1;
            let gap_mid = ((prev.origin.y + prev.size.y) + next.origin.y) * 0.5;
            gap_mid - REORDER_INSERTION_LINE_HEIGHT * 0.5
        };
        Some(Rect::new(
            list_rect.origin.x,
            y,
            list_rect.size.x.max(1.0),
            REORDER_INSERTION_LINE_HEIGHT,
        ))
    }

    /// 在活跃指针拖拽态下计算顶层 Overlay 紧凑幽灵条的矩形（跟随指针、宽度受限且高度锁定 `44px`）。
    #[must_use]
    pub fn ghost_bar_rect(&self, list_width: f32) -> Option<Rect> {
        let session = self.drag.as_ref().filter(|s| s.active)?;
        let width = list_width.clamp(180.0, REORDER_GHOST_BAR_MAX_WIDTH);
        Some(Rect::new(
            (session.pointer_pos.x - REORDER_HANDLE_INSET_X - REORDER_HANDLE_SLOT_WIDTH * 0.5)
                .max(0.0),
            (session.pointer_pos.y - REORDER_GHOST_BAR_HEIGHT * 0.5).max(0.0),
            width,
            REORDER_GHOST_BAR_HEIGHT,
        ))
    }
}

/// 兼容升级后的泛型可重排列表状态容器（取代原 `virtual_views.rs` 空壳占位）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReorderableListState<T> {
    /// 当前有序条目集合。
    pub items: Vec<T>,
    /// 当前正在拖拽的原始索引（与 `controller.drag` 同步）。
    pub dragging_idx: Option<usize>,
    /// 当前拖拽预览落点索引（与 `controller.drag` 同步）。
    pub drop_target_idx: Option<usize>,
    /// 内嵌的正交重排状态机控制器。
    pub controller: ReorderableListController,
}

impl<T> ReorderableListState<T> {
    /// 使用初始条目列表创建可重排列表状态。
    #[must_use]
    pub fn new(items: Vec<T>) -> Self {
        Self {
            items,
            dragging_idx: None,
            drop_target_idx: None,
            controller: ReorderableListController::new(),
        }
    }

    /// 将索引 `from` 处的元素移动到索引 `to` 处。
    pub fn move_item(&mut self, from: usize, to: usize) -> bool {
        if from >= self.items.len() || to >= self.items.len() || from == to {
            return false;
        }
        let item = self.items.remove(from);
        self.items.insert(to, item);
        true
    }

    /// 应用一次 [`ReorderMove`] 并同步 `dragging_idx` / `drop_target_idx`。
    pub fn apply_move(&mut self, mv: ReorderMove) -> bool {
        let moved = mv.apply_to(&mut self.items);
        self.sync_drag_indices();
        moved
    }

    /// 将 `controller.drag` 中的起止索引同步到公开字段。
    pub fn sync_drag_indices(&mut self) {
        if let Some(drag) = self.controller.drag.as_ref().filter(|d| d.active) {
            self.dragging_idx = Some(drag.origin_index);
            self.drop_target_idx = Some(drag.target_index);
        } else {
            self.dragging_idx = None;
            self.drop_target_idx = None;
        }
    }
}

/// 复用左侧 `dx = 17px`、`24×20px` 图标槽的六点抓手控件。
///
/// - 带图标卡片：静息时呈现原始 [`SettingsIconSlot`]，悬停/聚焦/抓起时平滑切换为高对比 `FluentIcon::DragHandle`；
/// - 无图标卡片：静息时低对比（`0.45`）常驻 `FluentIcon::DragHandle`，悬停/聚焦/抓起时提亮至 `1.0`；
/// - 焦点节点自动声明 `shortcut_context = "ReorderableItem"`，在 Step 2.8 直接消费
///   `WidgetInputEvent::Command`（`REORDER_MOVE_UP/DOWN/TOP/BOTTOM`）并通过确定性 `WidgetIntent` 通知宿主。
#[derive(Clone, Debug, PartialEq)]
pub struct ReorderHandleSlotWidget {
    /// 所属列表稳定键。
    pub list_key: u64,
    /// 当前条目的稳定业务 ID（非列表索引）。
    pub item_id: u64,
    /// 条目可读标题（用于无障碍名称与播报）。
    pub item_label: String,
    /// 1-based 当前位置（用于无障碍描述）。
    pub position: usize,
    /// 列表总条目数（用于无障碍描述）。
    pub total: usize,
    /// 卡片原本的前置图标槽位（可为 `ExplicitlyIconless`）。
    pub icon_slot: SettingsIconSlot,
    /// 父卡片或抓手当前是否处于悬停或聚焦态。
    pub active_highlight: bool,
    /// 当前条目是否处于被抓起态（活跃指针拖拽或 `Space` 键盘拾起）。
    pub grabbed: bool,
    /// 当前是否处于键盘 `Space` 拾起态（启用无修饰方向键/Home/End/Escape 步进与回滚）。
    pub keyboard_grabbed: bool,
    /// 绘制层序键。
    pub z: u16,
}

impl ReorderHandleSlotWidget {
    /// 构造复用 `24×20px` 图标槽位的抓手控件。
    #[must_use]
    #[expect(clippy::too_many_arguments)]
    pub fn new(
        list_key: u64,
        item_id: u64,
        item_label: impl Into<String>,
        position: usize,
        total: usize,
        icon_slot: SettingsIconSlot,
        active_highlight: bool,
        grabbed: bool,
        keyboard_grabbed: bool,
    ) -> Self {
        Self {
            list_key,
            item_id,
            item_label: item_label.into(),
            position,
            total,
            icon_slot,
            active_highlight,
            grabbed,
            keyboard_grabbed,
            z: 704,
        }
    }

    /// 决定当前帧在 `24×20px` 槽位内应展示抓手还是原始图标，以及抓手的不透明度。
    #[must_use]
    pub fn should_show_grip(&self, control: ControlState) -> bool {
        let hovered_or_focused = self.active_highlight
            || self.grabbed
            || control.focused
            || !matches!(control.phase, PointerPhase::Idle);
        if self.icon_slot.has_icon() {
            hovered_or_focused
        } else {
            true
        }
    }

    /// 计算抓手绘制不透明度（无图标静息 `0.45`，悬停/聚焦/抓起 `1.0`）。
    #[must_use]
    pub fn grip_opacity(&self, control: ControlState) -> f32 {
        let highlighted = self.active_highlight
            || self.grabbed
            || control.focused
            || !matches!(control.phase, PointerPhase::Idle);
        if highlighted {
            REORDER_HANDLE_ACTIVE_OPACITY
        } else {
            REORDER_HANDLE_REST_OPACITY
        }
    }
}

impl UiWidget for ReorderHandleSlotWidget {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(REORDER_HANDLE_SLOT_WIDTH, REORDER_HANDLE_SLOT_HEIGHT)
    }

    fn reduce(
        &self,
        _state: &mut Self::State,
        _rect: Rect,
        event: &WidgetInputEvent,
        _ctx: &WidgetReduceCtx,
    ) -> WidgetReduceOutcome {
        match event {
            WidgetInputEvent::Command { id, .. } => {
                if let Some(dir) = ReorderDirection::from_command_id(id.as_str()) {
                    let intent_key = reorder_command_intent_key(self.list_key, self.item_id, dir);
                    return WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                        sub_key: Some(intent_key),
                    });
                }
                WidgetReduceOutcome::ignored()
            }
            // shortcut-gate: allow: Space 拾放模态重排（聚焦项内方向键/Escape 取消，主路径已接入 ReorderableItem CommandId）
            WidgetInputEvent::KeyDown(chord) => {
                let no_mods = !chord.ctrl && !chord.shift && !chord.alt && !chord.meta;
                if no_mods && matches!(chord.key, KeyName::Named("Space") | KeyName::Char(' ')) {
                    let toggle_key = reorder_grab_toggle_key(self.list_key, self.item_id);
                    return WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                        sub_key: Some(toggle_key),
                    });
                }
                if self.keyboard_grabbed && no_mods {
                    let dir = match chord.key {
                        KeyName::Named("ArrowUp") => Some(ReorderDirection::Up),
                        KeyName::Named("ArrowDown") => Some(ReorderDirection::Down),
                        KeyName::Named("Home") => Some(ReorderDirection::Top),
                        KeyName::Named("End") => Some(ReorderDirection::Bottom),
                        KeyName::Named("Escape") => {
                            let cancel_key = reorder_grab_cancel_key(self.list_key, self.item_id);
                            return WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                                sub_key: Some(cancel_key),
                            });
                        }
                        _ => None,
                    };
                    if let Some(dir) = dir {
                        let intent_key =
                            reorder_command_intent_key(self.list_key, self.item_id, dir);
                        return WidgetReduceOutcome::with_intent(WidgetIntent::Activate {
                            sub_key: Some(intent_key),
                        });
                    }
                }
                WidgetReduceOutcome::ignored()
            }
            _ => WidgetReduceOutcome::ignored(),
        }
    }

    fn emit_laid_out(
        &self,
        node: u64,
        rect: Rect,
        control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut primitives = Vec::new();
        let mut icons: Vec<IconDrawCommand> = Vec::new();

        if self.should_show_grip(control) {
            let ink = if self.grabbed || matches!(control.phase, PointerPhase::Pressed) {
                Token::ACCENT
            } else if self.active_highlight
                || control.focused
                || matches!(control.phase, PointerPhase::Hovered)
            {
                Token::TEXT_PRIMARY
            } else {
                Token::TEXT_SECONDARY
            };
            let opacity = self.grip_opacity(control);
            push_widget_icon_command_with_motion_and_opacity(
                &WidgetIcon::fluent(FluentIcon::DragHandle),
                rect,
                16.0,
                ink,
                opacity,
                control.disabled,
                self.z,
                Some(icon_motion_m1_dense(0, None, control.disabled, false)),
                &mut icons,
            );
        } else {
            emit_settings_icon_slot(
                &self.icon_slot,
                rect,
                Token::TEXT_PRIMARY,
                control.disabled,
                self.z,
                &mut primitives,
                &mut icons,
            );
        }

        let mut actions = A11yActions::single(A11yAction::Focus);
        actions.insert(A11yAction::Click);
        let label = format!(
            "Reorder {}, position {} of {}",
            self.item_label, self.position, self.total
        );
        let mut a11y = A11yNode::new(Role::Button, label, rect)
            .with_focusable(true)
            .with_position_in_set(self.position, self.total)
            .with_actions(actions);
        if self.keyboard_grabbed {
            a11y = a11y.with_description("Picked up for keyboard reordering");
        }

        let focus_node = FocusNode::new(FocusId::new(node))
            .with_shortcut_context(builtin_contexts::REORDERABLE_ITEM);

        let mut out = WidgetOutput {
            primitives,
            icons,
            hit: Some(HitRegion::ui(node, u32::from(self.z), rect)),
            a11y: Some(a11y),
            focusable: true,
            ..Default::default()
        };
        out.focus_emits.push(FocusEmit::Node(focus_node));
        out
    }
}

/// 拖拽重排落点 `2px` 强调色插入指示线控件。
#[derive(Clone, Debug, PartialEq)]
pub struct ReorderInsertionLineWidget {
    /// 绘制层序键（高于卡片内容）。
    pub z: u16,
}

impl Default for ReorderInsertionLineWidget {
    fn default() -> Self {
        Self { z: 960 }
    }
}

impl UiWidget for ReorderInsertionLineWidget {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(120.0, REORDER_INSERTION_LINE_HEIGHT)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut line = primitive::instance(
            rect,
            [1.0; 4],
            Token::ACCENT,
            Token::NONE,
            0.0,
            0.0,
            PrimType::Line,
            SubElement::Background,
            self.z,
        );
        line.prim_type_and_flags |= u32::from(PrimFlags::NO_AA.bits()) << 16;
        WidgetOutput {
            primitives: vec![line],
            ..Default::default()
        }
    }
}

/// 顶层 Overlay 紧凑幽灵条控件（拖拽展开卡或普通卡片时显示，逃逸 `NodeFlags::CLIP` 裁切）。
#[derive(Clone, Debug, PartialEq)]
pub struct ReorderGhostBarWidget {
    /// 幽灵条标题文案。
    pub title: String,
    /// 绘制层序键。
    pub z: u16,
}

impl ReorderGhostBarWidget {
    /// 创建紧凑幽灵条描述符。
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            z: 1400,
        }
    }
}

impl UiWidget for ReorderGhostBarWidget {
    type State = ();

    fn intrinsic_size(&self, _text_ctx: &mut TextCtx<'_>) -> Vec2 {
        Vec2::new(260.0, REORDER_GHOST_BAR_HEIGHT)
    }

    fn emit_laid_out(
        &self,
        _node: u64,
        rect: Rect,
        _control: ControlState,
        _state: &Self::State,
        _text_ctx: &mut TextCtx<'_>,
    ) -> WidgetOutput {
        let mut primitives: Vec<GpuPrimitiveInstance> = Vec::with_capacity(2);
        primitives.push(primitive::outlined(
            rect,
            REORDER_GHOST_BAR_RADIUS,
            Token::CARD_BG,
            Token::ACCENT,
            1.0,
            0.0,
            self.z,
        ));
        let mut icons = Vec::new();
        let grip_rect = Rect::new(
            rect.origin.x + REORDER_HANDLE_INSET_X,
            rect.origin.y + (rect.size.y - REORDER_HANDLE_SLOT_HEIGHT) * 0.5,
            REORDER_HANDLE_SLOT_WIDTH,
            REORDER_HANDLE_SLOT_HEIGHT,
        );
        push_widget_icon_command_with_opacity(
            &WidgetIcon::fluent(FluentIcon::DragHandle),
            grip_rect,
            16.0,
            Token::ACCENT,
            1.0,
            false,
            self.z + 1,
            &mut icons,
        );
        WidgetOutput {
            primitives,
            icons,
            a11y: Some(
                A11yNode::new(Role::Status, format!("Dragging {}", self.title), rect)
                    .with_live(Live::Polite),
            ),
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_rects() -> Vec<(u64, Rect)> {
        vec![
            (101, Rect::new(0.0, 0.0, 400.0, 69.0)),
            (102, Rect::new(0.0, 72.0, 400.0, 69.0)),
            (103, Rect::new(0.0, 144.0, 400.0, 69.0)),
        ]
    }

    #[test]
    fn baseline_constants_match_win11_59px_contract() {
        assert!((REORDER_HANDLE_INSET_X - 17.0).abs() < f32::EPSILON);
        assert!((REORDER_HANDLE_SLOT_WIDTH - 24.0).abs() < f32::EPSILON);
        assert!((REORDER_HANDLE_SLOT_HEIGHT - 20.0).abs() < f32::EPSILON);
        assert!((REORDER_HANDLE_ICON_GAP - 18.0).abs() < f32::EPSILON);
        assert!((REORDER_TEXT_BASELINE_X - 59.0).abs() < f32::EPSILON);
        assert!((REORDER_CARD_STACK_GAP - 3.0).abs() < f32::EPSILON);
        assert!((REORDER_INSERTION_LINE_HEIGHT - 2.0).abs() < f32::EPSILON);
    }

    #[test]
    fn stable_item_id_is_deterministic_and_non_zero() {
        let a = stable_reorder_item_id("rule-alpha");
        let b = stable_reorder_item_id("rule-beta");
        assert_ne!(a, 0);
        assert_ne!(b, 0);
        assert_ne!(a, b);
        assert_eq!(a, stable_reorder_item_id("rule-alpha"));
    }

    #[test]
    fn pointer_drag_respects_threshold_and_commits_reorder_with_announcement() {
        let mut ctrl = ReorderableListController::new();
        let rects = sample_rects();
        let ids = [101, 102, 103];

        ctrl.begin_pointer_press(101, 0, Vec2::new(25.0, 34.0), "Alpha", true);
        // 低于 5dp 阈值不触发拖拽。
        let small = ctrl.update_pointer_move(Vec2::new(25.0, 37.0), &rects);
        assert!(!ctrl.is_dragging());
        assert_eq!(small.begin_drag_item, None);

        // 越过阈值拖到第三张卡下方。
        let active = ctrl.update_pointer_move(Vec2::new(25.0, 200.0), &rects);
        assert!(ctrl.is_dragging());
        assert_eq!(active.begin_drag_item, Some(101));
        assert!(
            ctrl.insertion_line_rect(Rect::new(0.0, 0.0, 400.0, 213.0), &rects)
                .is_some()
        );
        assert!(ctrl.ghost_bar_rect(400.0).is_some());

        let drop = ctrl.finish_pointer_release(&ids);
        assert!(!ctrl.is_dragging());
        assert_eq!(drop.finish_drag_item, Some(101));
        assert_eq!(
            drop.moved,
            Some(ReorderMove {
                item_id: 101,
                from_index: 0,
                to_index: 2,
            })
        );
        assert_eq!(drop.focus_item_id, Some(101));
        assert!(drop.bring_into_view);
        assert_eq!(
            drop.live_announcement.as_deref(),
            Some("Moved Alpha to position 3 of 3")
        );
    }

    #[test]
    fn pointer_drag_cancel_rolls_back_without_mutation() {
        let mut ctrl = ReorderableListController::new();
        let rects = sample_rects();

        ctrl.begin_pointer_press(102, 1, Vec2::new(25.0, 100.0), "Beta", false);
        let _ = ctrl.update_pointer_move(Vec2::new(25.0, 10.0), &rects);
        assert!(ctrl.is_dragging());

        let cancelled = ctrl.cancel_pointer_drag();
        assert!(!ctrl.is_dragging());
        assert!(cancelled.cancel_drag);
        assert!(cancelled.moved.is_none());
        assert_eq!(cancelled.focus_item_id, Some(102));
        assert_eq!(
            cancelled.live_announcement.as_deref(),
            Some("Reorder cancelled for Beta")
        );
    }

    #[test]
    fn keyboard_commands_and_space_grab_produce_stable_id_moves_and_announcements() {
        let mut ctrl = ReorderableListController::new();
        let ids = [101, 102, 103];

        let down = ctrl.handle_command(101, "Alpha", &ids, builtin_commands::REORDER_MOVE_DOWN);
        assert_eq!(
            down.moved,
            Some(ReorderMove {
                item_id: 101,
                from_index: 0,
                to_index: 1,
            })
        );
        assert_eq!(down.focus_item_id, Some(101));
        assert!(down.bring_into_view);
        assert_eq!(
            down.live_announcement.as_deref(),
            Some("Moved Alpha to position 2 of 3")
        );

        let bottom = ctrl.handle_command(101, "Alpha", &ids, builtin_commands::REORDER_MOVE_BOTTOM);
        assert_eq!(
            bottom.moved,
            Some(ReorderMove {
                item_id: 101,
                from_index: 0,
                to_index: 2,
            })
        );

        // 边界处不再移动但仍播报当前位置。
        let top_noop = ctrl.handle_command(101, "Alpha", &ids, builtin_commands::REORDER_MOVE_TOP);
        assert!(top_noop.consumed);
        assert!(top_noop.moved.is_none());
        assert_eq!(
            top_noop.live_announcement.as_deref(),
            Some("Alpha is already at position 1 of 3")
        );

        // Space 拾起 -> 移动 -> Escape 回滚。
        let picked = ctrl.toggle_keyboard_grab(102, "Beta", &ids);
        assert_eq!(ctrl.keyboard_grabbed_item_id(), Some(102));
        assert_eq!(
            picked.live_announcement.as_deref(),
            Some("Picked up Beta at position 2 of 3")
        );
        let reordered = [102, 101, 103];
        let cancel = ctrl.cancel_keyboard_grab(102, "Beta", &reordered);
        assert_eq!(ctrl.keyboard_grabbed_item_id(), None);
        assert_eq!(
            cancel.moved,
            Some(ReorderMove {
                item_id: 102,
                from_index: 0,
                to_index: 1,
            })
        );
    }

    #[test]
    fn handle_slot_visibility_matches_icon_and_iconless_rules() {
        let with_icon = ReorderHandleSlotWidget::new(
            1,
            101,
            "Alpha",
            1,
            3,
            SettingsIconSlot::fluent(FluentIcon::Globe),
            false,
            false,
            false,
        );
        let rest = ControlState::default();
        let hovered = ControlState {
            phase: PointerPhase::Hovered,
            ..Default::default()
        };
        assert!(!with_icon.should_show_grip(rest));
        assert!(with_icon.should_show_grip(hovered));

        let iconless = ReorderHandleSlotWidget::new(
            1,
            102,
            "Beta",
            2,
            3,
            SettingsIconSlot::ExplicitlyIconless,
            false,
            false,
            false,
        );
        assert!(iconless.should_show_grip(rest));
        assert!((iconless.grip_opacity(rest) - REORDER_HANDLE_REST_OPACITY).abs() < f32::EPSILON);
        assert!(
            (iconless.grip_opacity(hovered) - REORDER_HANDLE_ACTIVE_OPACITY).abs() < f32::EPSILON
        );
    }
}
