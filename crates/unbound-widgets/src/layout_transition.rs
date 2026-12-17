//! 内置集合、表格、树与搜索控件的声明式 FLIP 布局过渡桥接与手动拖拽抑制契约。
//!
//! 职责：
//! - 为 `unbound-widgets` 内置集合控件提供跨帧稳定的业务键派生（绝不使用裸 `NodeId` 或虚拟化槽位下标）；
//! - 统一封装 [`unbound_anim::LayoutTransitionState`]，自动处理首帧挂载、容器尺寸变化（Resize）、
//!   滚动偏移变化、`dataset_epoch` 换代、[`MotionCategory::LayoutTransition`] 策略关闭 / `reduced_motion`
//!   时的 0ms 瞬切同步基线；
//! - 自动绑定 ADR-0125 [`crate::reorder::ReorderDragSession`]（`is_dragging()` + `DragFinish::Drop` /
//!   `persisted_reorder_revision()`）与 ADR-0122 [`crate::reorderable_list::ReorderableListController`]
//!   （指针拖拽 + 键盘抓起/提交），确保手动拖拽过程及落位提交帧 100% 0ms 瞬切、绝不回放排序动画；
//! - 显式排除已有独立弹簧动画器的 [`crate::toast::ToastStack`]，避免双重动画冲突。

use rustc_hash::FxHashMap;
use unbound_anim::{
    ExitingLayoutItem, LayoutItemSnapshot, LayoutItemTransform, LayoutTransitionAxis,
    LayoutTransitionKind, LayoutTransitionOptions, LayoutTransitionState,
    LayoutTransitionStepResult, MotionCategory, MotionPolicy,
};
use unbound_gpu::GpuTransform;
use unbound_math::{Rect, Vec2};

use crate::SceneCollector;

/// 容器尺寸或滚动偏移变化触发自动抑制的最小阈值（逻辑像素，dp）。
pub const SUPPRESS_DELTA_EPSILON_DP: f32 = 0.5;

/// 虚拟视口逻辑滚动比例变化触发自动抑制的最小阈值。
pub const SUPPRESS_SCROLL_RATIO_EPSILON: f64 = 1e-5;

/// 单帧 FLIP 抑制判定的统一输入（由 `unbound-widgets` 与 `unbound-app` 共享同一事实源）。
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct SuppressionEvalInput {
    /// 布局主轴方向（决定自撑开容器的主轴与交叉轴区分）。
    pub axis: LayoutTransitionAxis,
    /// 数据集世代号（换代时 0ms 瞬切）。
    pub dataset_epoch: u64,
    /// 调用方显式抑制标志（如框选冻结、侧栏推挤、异步尺寸回填）。
    pub explicit_suppressed: bool,
    /// 手动拖拽重排抑制信号（ADR-0125 / ADR-0122）。
    pub reorder: ReorderSuppressionSignal,
    /// 可选的外层窗口视口尺寸（窗口 Resize 时 0ms 瞬切）。
    pub window_viewport_size: Option<Vec2>,
    /// 可选的外层滚动视口或显式局部视口尺寸（滚动视口 Resize 时 0ms 瞬切）。
    pub outer_viewport_size: Option<Vec2>,
    /// 当前作用域自身的布局尺寸。
    pub scope_size: Vec2,
    /// 作用域主轴尺寸是否为 `Dim::AUTO`（自撑开内容容器过滤/增删条目时不得误判 Resize）。
    pub main_axis_auto: bool,
    /// 当前容器逻辑滚动偏移（dp）。
    pub scroll_offset: Vec2,
    /// 可选的虚拟视口逻辑滚动比例。
    pub scroll_ratio: Option<f64>,
    /// 全局及五分类正交动效策略。
    pub policy: MotionPolicy,
}

/// 单帧 FLIP 抑制判定结果。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SuppressionDecision {
    /// 是否应立即执行 `snap_baseline()` 0ms 瞬切（含首次挂载、抑制态或策略禁用）。
    pub should_snap: bool,
    /// 本帧是否处于非首次挂载的显式/外部抑制态（Resize、滚动、拖拽提交、换代等）。
    pub suppressed_non_mount: bool,
    /// 动效策略是否禁用 `MotionCategory::LayoutTransition`（含 `reduced_motion`）。
    pub policy_disabled: bool,
}

/// `unbound-widgets` 与 `unbound-app` 共用的单一事实源 FLIP 抑制门控状态机。
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct LayoutTransitionSuppressionGate {
    initialized: bool,
    last_dataset_epoch: u64,
    last_window_viewport_size: Option<Vec2>,
    last_outer_viewport_size: Option<Vec2>,
    last_scope_size: Vec2,
    last_scroll_offset: Vec2,
    last_scroll_ratio: Option<f64>,
    last_reorder_revision: u64,
}

impl LayoutTransitionSuppressionGate {
    /// 创建尚未建立基线的抑制门控。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            initialized: false,
            last_dataset_epoch: 0,
            last_window_viewport_size: None,
            last_outer_viewport_size: None,
            last_scope_size: Vec2::ZERO,
            last_scroll_offset: Vec2::ZERO,
            last_scroll_ratio: None,
            last_reorder_revision: 0,
        }
    }

    /// 评估本帧是否触发 FLIP 抑制/瞬切，并推进内部跨帧基线。
    pub fn evaluate(&mut self, input: SuppressionEvalInput) -> SuppressionDecision {
        let first_mount = !self.initialized;
        let epoch_changed = self.initialized && input.dataset_epoch != self.last_dataset_epoch;
        let reorder_committed =
            self.initialized && input.reorder.commit_revision != self.last_reorder_revision;

        let delta_exceeds = |a: Vec2, b: Vec2| {
            (a.x - b.x).abs() > SUPPRESS_DELTA_EPSILON_DP
                || (a.y - b.y).abs() > SUPPRESS_DELTA_EPSILON_DP
        };

        let window_resized = self.initialized
            && match (self.last_window_viewport_size, input.window_viewport_size) {
                (Some(prev), Some(curr)) => delta_exceeds(curr, prev),
                _ => false,
            };

        let outer_viewport_resized = self.initialized
            && match (self.last_outer_viewport_size, input.outer_viewport_size) {
                (Some(prev), Some(curr)) => delta_exceeds(curr, prev),
                _ => false,
            };

        // 区分“外部容器 Resize / 侧栏推挤”与“`height: auto` / `ScrollScope` 内容区增删条目自撑开”：
        // 交叉轴尺寸变化（如侧栏推挤导致列表宽度改变）始终视为 Resize 抑制；
        // 主轴尺寸变化仅当主轴为定长（非 `Dim::AUTO`）时才视为容器 Resize。
        let dx = (input.scope_size.x - self.last_scope_size.x).abs();
        let dy = (input.scope_size.y - self.last_scope_size.y).abs();
        let scope_resized = self.initialized
            && match input.axis {
                LayoutTransitionAxis::Horizontal => {
                    dy > SUPPRESS_DELTA_EPSILON_DP
                        || (!input.main_axis_auto && dx > SUPPRESS_DELTA_EPSILON_DP)
                }
                LayoutTransitionAxis::Vertical => {
                    dx > SUPPRESS_DELTA_EPSILON_DP
                        || (!input.main_axis_auto && dy > SUPPRESS_DELTA_EPSILON_DP)
                }
            };

        let resized = window_resized || outer_viewport_resized || scope_resized;
        let scroll_offset_changed =
            self.initialized && delta_exceeds(input.scroll_offset, self.last_scroll_offset);
        let scroll_ratio_changed = self.initialized
            && match (self.last_scroll_ratio, input.scroll_ratio) {
                (Some(prev), Some(curr)) => (curr - prev).abs() > SUPPRESS_SCROLL_RATIO_EPSILON,
                (None, None) => false,
                _ => true,
            };
        let policy_disabled = !input
            .policy
            .effective_enabled(MotionCategory::LayoutTransition);

        let suppressed_non_mount = input.explicit_suppressed
            || input.reorder.active_drag
            || reorder_committed
            || epoch_changed
            || resized
            || scroll_offset_changed
            || scroll_ratio_changed;
        let should_snap = first_mount || suppressed_non_mount || policy_disabled;

        self.initialized = true;
        self.last_dataset_epoch = input.dataset_epoch;
        self.last_window_viewport_size = input.window_viewport_size;
        self.last_outer_viewport_size = input.outer_viewport_size;
        self.last_scope_size = input.scope_size;
        self.last_scroll_offset = input.scroll_offset;
        self.last_scroll_ratio = input.scroll_ratio;
        self.last_reorder_revision = input.reorder.commit_revision;

        SuppressionDecision {
            should_snap,
            suppressed_non_mount,
            policy_disabled,
        }
    }

    /// 标记已通过显式 `snap_baseline` 建立基线。
    pub fn mark_initialized(&mut self) {
        self.initialized = true;
    }
}

/// FNV-1a 64-bit 偏移基值。
const FNV1A_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
/// FNV-1a 64-bit 质数。
const FNV1A_PRIME: u64 = 0x0100_0000_01b3;

/// 以命名空间与稳定业务字符串派生跨帧不变的 64 位业务键（永不为 0）。
///
/// 严禁传入裸 `NodeId` 或虚拟化环形槽位下标。
#[must_use]
pub fn stable_layout_item_key(namespace: &str, business_id: &str) -> u64 {
    let mut hash = FNV1A_OFFSET_BASIS;
    for &b in namespace.as_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV1A_PRIME);
    }
    hash ^= 0xFF;
    hash = hash.wrapping_mul(FNV1A_PRIME);
    for &b in business_id.as_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV1A_PRIME);
    }
    if hash == 0 { 1 } else { hash }
}

/// 以命名空间与双段稳定业务键（如 `(segment_key, path)`）派生跨帧不变的 64 位业务键（永不为 0）。
///
/// 通过分隔字节避免两段字符串拼接歧义，严禁传入视觉下标。
#[must_use]
pub fn stable_layout_item_key_pair(namespace: &str, scope_part: &str, item_part: &str) -> u64 {
    let mut hash = FNV1A_OFFSET_BASIS;
    for &b in namespace.as_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV1A_PRIME);
    }
    hash ^= 0xFD;
    hash = hash.wrapping_mul(FNV1A_PRIME);
    for &b in scope_part.as_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV1A_PRIME);
    }
    hash ^= 0xFC;
    hash = hash.wrapping_mul(FNV1A_PRIME);
    for &b in item_part.as_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV1A_PRIME);
    }
    if hash == 0 { 1 } else { hash }
}

/// 规范化路径字符串以生成跨平台一致的稳定业务键（统一 `/` 分隔符并折叠末尾冗余斜杠，保留根目录）。
#[must_use]
pub fn normalize_path_for_layout_key(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let normalized = trimmed.replace('\\', "/");
    let mut out = String::with_capacity(normalized.len());
    let mut prev_slash = false;
    for (idx, ch) in normalized.chars().enumerate() {
        if ch == '/' {
            // 保留 UNC 前缀 `//`，其余连续斜杠折叠为单个 `/`
            if !prev_slash || idx == 1 {
                out.push('/');
            }
            prev_slash = true;
        } else {
            out.push(ch);
            prev_slash = false;
        }
    }
    // 去除末尾冗余斜杠，但保留根 `/`、UNC 根 `//` 与盘符根 `C:/`
    while out.len() > 1 && out.ends_with('/') {
        let bytes = out.as_bytes();
        let is_drive_root = bytes.len() == 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
        let is_unc_root = bytes == b"//";
        if is_drive_root || is_unc_root {
            break;
        }
        out.pop();
    }
    out
}

/// 以命名空间与稳定 64 位业务标识派生跨帧不变的布局过渡条目键（永不为 0）。
#[must_use]
pub fn stable_layout_item_key_u64(namespace: &str, business_id: u64) -> u64 {
    let mut hash = FNV1A_OFFSET_BASIS;
    for &b in namespace.as_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV1A_PRIME);
    }
    hash ^= 0xFE;
    hash = hash.wrapping_mul(FNV1A_PRIME);
    for b in business_id.to_le_bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV1A_PRIME);
    }
    if hash == 0 { 1 } else { hash }
}

/// 从一组可见文本标签派生跨帧稳定的业务键（同名标签按出现次序确定性消歧）。
#[must_use]
pub fn stable_layout_item_keys_from_labels(namespace: &str, labels: &[String]) -> Vec<u64> {
    let mut counts: FxHashMap<&str, usize> = FxHashMap::default();
    let mut out = Vec::with_capacity(labels.len());
    for label in labels {
        let seen = counts.entry(label.as_str()).or_insert(0);
        let ordinal = *seen;
        *seen += 1;
        if ordinal == 0 {
            out.push(stable_layout_item_key(namespace, label));
        } else {
            let disambiguated = format!("{label}#{ordinal}");
            out.push(stable_layout_item_key(namespace, &disambiguated));
        }
    }
    out
}

/// 从多列单元格文本矩阵派生跨帧稳定的行业务键（同内容行按出现次序确定性消歧）。
#[must_use]
pub fn stable_layout_row_keys_from_cells(namespace: &str, rows: &[Vec<String>]) -> Vec<u64> {
    let mut counts: FxHashMap<u64, usize> = FxHashMap::default();
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let mut h = FNV1A_OFFSET_BASIS;
        for cell in row {
            for &b in cell.as_bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(FNV1A_PRIME);
            }
            h ^= 0x1F;
            h = h.wrapping_mul(FNV1A_PRIME);
        }
        let seen = counts.entry(h).or_insert(0);
        let ordinal = *seen;
        *seen += 1;
        let combined = if ordinal == 0 {
            h
        } else {
            h.wrapping_mul(FNV1A_PRIME) ^ (ordinal as u64)
        };
        out.push(stable_layout_item_key_u64(namespace, combined));
    }
    out
}

/// 将屏幕/视口坐标下的条目矩形转换为扣除容器原点与滚动偏移的容器内容局部坐标。
#[must_use]
pub fn to_container_local_rect(
    item_rect: Rect,
    viewport_origin: Vec2,
    scroll_offset: Vec2,
) -> Rect {
    Rect::new(
        item_rect.origin.x - viewport_origin.x + scroll_offset.x,
        item_rect.origin.y - viewport_origin.y + scroll_offset.y,
        item_rect.size.x,
        item_rect.size.y,
    )
}

/// 手动重排（ADR-0125 / ADR-0122）向 FLIP 布局过渡透传的抑制信号。
///
/// - 当 `active_drag == true` 时：处于手动拖拽或键盘抓起态，必须 0ms 瞬切同步基线；
/// - 当 `commit_revision` 相对上一帧发生变化时：本帧发生了 `DragFinish::Drop` 落位提交或
///   键盘重排提交，必须在同帧执行 `snap_baseline()` 0ms 瞬切，绝不回放排序动画。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ReorderSuppressionSignal {
    /// 当前是否处于手动拖拽或键盘抓起态。
    pub active_drag: bool,
    /// 手动重排提交单调修订号（含 `DragFinish::Drop`、`persisted_reorder_revision` 或键盘提交）。
    pub commit_revision: u64,
}

impl ReorderSuppressionSignal {
    /// 无手动拖拽抑制的默认信号。
    #[must_use]
    pub const fn none() -> Self {
        Self {
            active_drag: false,
            commit_revision: 0,
        }
    }

    /// 构造指定拖拽态与提交修订号的抑制信号。
    #[must_use]
    pub const fn new(active_drag: bool, commit_revision: u64) -> Self {
        Self {
            active_drag,
            commit_revision,
        }
    }

    /// 从 ADR-0125 [`crate::reorder::ReorderDragSession`] 与持久化/提交修订号构建抑制信号。
    #[must_use]
    pub const fn from_drag_session(
        session: &crate::reorder::ReorderDragSession,
        persisted_revision: u64,
    ) -> Self {
        let drop_rev = session.drop_commit_revision();
        let rev = if drop_rev > persisted_revision {
            drop_rev
        } else {
            persisted_revision
        };
        Self {
            active_drag: session.is_dragging(),
            commit_revision: rev,
        }
    }

    /// 从 ADR-0122 [`crate::reorderable_list::ReorderableListController`] 构建抑制信号。
    #[must_use]
    pub fn from_reorderable_list(
        controller: &crate::reorderable_list::ReorderableListController,
    ) -> Self {
        Self {
            active_drag: controller.is_dragging()
                || controller.keyboard_grabbed_item_id().is_some(),
            commit_revision: controller.reorder_commit_revision(),
        }
    }

    /// 合并两个来源的抑制信号（任一拖拽即抑制，修订号取非交换折叠哈希以免遗漏单侧递增）。
    #[must_use]
    pub const fn combine(self, other: Self) -> Self {
        Self {
            active_drag: self.active_drag || other.active_drag,
            commit_revision: self
                .commit_revision
                .wrapping_add(other.commit_revision.rotate_left(17)),
        }
    }
}

/// 跨帧手动重排抑制追踪器：适合在声明式 `ViewBuilder::layout_transition_scope` 中直接计算
/// `LayoutTransitionConfig::with_suppressed(tracker.should_suppress(signal))`。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ReorderSuppressionTracker {
    initialized: bool,
    last_commit_revision: u64,
}

impl ReorderSuppressionTracker {
    /// 创建新的抑制追踪器。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            initialized: false,
            last_commit_revision: 0,
        }
    }

    /// 根据本帧抑制信号判断本帧是否应抑制 FLIP（拖拽中或提交修订号变更同帧返回 `true`）。
    pub fn should_suppress(&mut self, signal: ReorderSuppressionSignal) -> bool {
        let revision_changed =
            self.initialized && signal.commit_revision != self.last_commit_revision;
        self.initialized = true;
        self.last_commit_revision = signal.commit_revision;
        signal.active_drag || revision_changed
    }

    /// 重置追踪器内部修订号基线。
    pub fn reset(&mut self) {
        self.initialized = false;
        self.last_commit_revision = 0;
    }
}

/// 单个内置控件本帧产出的声明式 FLIP 布局快照。
///
/// `items` 均使用跨帧稳定业务键与容器局部坐标（已扣除 `viewport_rect.origin` 与 `scroll_offset`），
/// 既可直接交由 [`WidgetLayoutTransition::reconcile`] 在控件层驱动，也可供运行时声明式作用域消费。
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetLayoutTransitionSnapshot {
    /// 控件可见视口矩形（屏幕/父坐标）。
    pub viewport_rect: Rect,
    /// 当前逻辑滚动偏移（dp）。
    pub scroll_offset: Vec2,
    /// 布局主轴方向（决定视口外条目滑入方向）。
    pub axis: LayoutTransitionAxis,
    /// 本帧可见/参与追踪的条目快照（容器内容局部坐标 + 稳定业务键）。
    pub items: Vec<LayoutItemSnapshot>,
    /// 自动绑定的手动重排抑制信号（ADR-0125 / ADR-0122 / 列宽拖拽等）。
    pub suppression: ReorderSuppressionSignal,
}

impl WidgetLayoutTransitionSnapshot {
    /// 构造一个空快照。
    #[must_use]
    pub fn empty(viewport_rect: Rect, axis: LayoutTransitionAxis) -> Self {
        Self {
            viewport_rect,
            scroll_offset: Vec2::ZERO,
            axis,
            items: Vec::new(),
            suppression: ReorderSuppressionSignal::none(),
        }
    }
}

/// 浮层下拉列表产出的 Overlay-aware FLIP 布局过渡快照。
///
/// 供运行时原生 Overlay-aware FLIP 通道按 `overlay_key` 统一归组多波浮层图元、
/// 按 `clip_rect` 严格裁切条目与退场 Ghost，并遵循浮层 4 条边界抑制契约：
/// 1. `closed -> open` 首帧 0ms 静默基线由 `overlay_motion` 独占进场；
/// 2. `open -> closed` 返回 `None` 触发运行时即时清场；
/// 3. 切换分段或下拉模式时变更 `dataset_epoch` 执行 0ms 瞬切；
/// 4. 条目键严格基于稳定业务键哈希，严禁视觉下标。
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayLayoutTransitionSnapshot {
    /// 浮层表面稳定键（与 `OverlaySurface::key` 对齐）。
    pub overlay_key: u64,
    /// 浮层列表内容裁切矩形（未变换坐标，Ghost 与条目严格不溢出弹窗底板）。
    pub clip_rect: Rect,
    /// 确定性数据集世代号（切换分段、下拉模式或数据源时变更以 0ms 瞬切）。
    pub dataset_epoch: u64,
    /// 显式抑制标志（为 `true` 时 0ms 瞬切并清空退场 Ghost）。
    pub suppressed: bool,
    /// 真实布局几何快照（含 `viewport_rect`、`scroll_offset` 与稳定业务键条目）。
    pub snapshot: WidgetLayoutTransitionSnapshot,
}

impl OverlayLayoutTransitionSnapshot {
    /// 使用浮层表面键、内容裁切区与真实布局几何快照构造浮层 FLIP 快照。
    #[must_use]
    pub const fn new(
        overlay_key: u64,
        clip_rect: Rect,
        snapshot: WidgetLayoutTransitionSnapshot,
    ) -> Self {
        Self {
            overlay_key,
            clip_rect,
            dataset_epoch: 0,
            suppressed: false,
            snapshot,
        }
    }

    /// 设置数据集世代号（切换分段或下拉模式时变更以执行 0ms 瞬切）。
    #[must_use]
    pub const fn with_dataset_epoch(mut self, dataset_epoch: u64) -> Self {
        self.dataset_epoch = dataset_epoch;
        self
    }

    /// 设置显式抑制标志（为 `true` 时 0ms 瞬切同步基线）。
    #[must_use]
    pub const fn with_suppressed(mut self, suppressed: bool) -> Self {
        self.suppressed = suppressed;
        self
    }
}

/// 面向内置集合、表格、树与搜索控件的统一 FLIP 布局过渡控制器。
#[derive(Clone, Debug, Default)]
pub struct WidgetLayoutTransition {
    state: LayoutTransitionState,
    options: LayoutTransitionOptions,
    gate: LayoutTransitionSuppressionGate,
    last_suppressed: bool,
}

impl WidgetLayoutTransition {
    /// 以指定主轴创建默认 FLIP 控制器（96 项并发上限、零错峰、支持进退场与尺寸插值）。
    #[must_use]
    pub fn new(axis: LayoutTransitionAxis) -> Self {
        Self {
            options: LayoutTransitionOptions {
                axis,
                ..LayoutTransitionOptions::default()
            },
            ..Self::default()
        }
    }

    /// 以自定义 [`LayoutTransitionOptions`] 创建控制器。
    #[must_use]
    pub fn with_options(options: LayoutTransitionOptions) -> Self {
        Self {
            options,
            ..Self::default()
        }
    }

    /// 返回当前生效的过渡参数配置。
    #[must_use]
    pub const fn options(&self) -> LayoutTransitionOptions {
        self.options
    }

    /// 更新底层过渡参数配置。
    pub fn set_options(&mut self, options: LayoutTransitionOptions) {
        self.options = options;
    }

    /// 对账单帧控件布局快照，返回对账后是否处于活跃 FLIP 过渡态。
    ///
    /// 以下情形将自动执行 `snap_baseline()`（0ms 瞬切同步基线、绝不误播动画）：
    /// - 首次挂载；
    /// - `extra_suppressed == true`；
    /// - `snapshot.suppression.active_drag == true`（ADR-0125 / ADR-0122 手动拖拽或键盘抓起中）；
    /// - `snapshot.suppression.commit_revision` 相对上一帧变更（手动拖拽落位提交帧或键盘重排提交帧）；
    /// - `dataset_epoch` 相对上一帧变更（跨目录/翻页/整体换数据集）；
    /// - 容器视口尺寸变更超过 `0.5dp`（Resize 帧）；
    /// - 容器滚动偏移变更超过 `0.5dp`（滚动帧，防止虚拟集合滚入/滚出误触 FLIP）；
    /// - `MotionPolicy` 禁用总开关、开启 `reduced_motion` 或关闭 `MotionCategory::LayoutTransition`。
    pub fn reconcile(
        &mut self,
        snapshot: &WidgetLayoutTransitionSnapshot,
        dataset_epoch: u64,
        extra_suppressed: bool,
        policy: MotionPolicy,
    ) -> bool {
        self.reconcile_inner(snapshot, dataset_epoch, extra_suppressed, false, policy)
    }

    /// 对主轴随内容自适应伸缩的浮层列表（如 `InputDropdown`）执行对账，
    /// 允许主轴高度随过滤增减自然变化而不误判为窗口 Resize 抑制。
    pub fn reconcile_auto_main_axis(
        &mut self,
        snapshot: &WidgetLayoutTransitionSnapshot,
        dataset_epoch: u64,
        extra_suppressed: bool,
        policy: MotionPolicy,
    ) -> bool {
        self.reconcile_inner(snapshot, dataset_epoch, extra_suppressed, true, policy)
    }

    fn reconcile_inner(
        &mut self,
        snapshot: &WidgetLayoutTransitionSnapshot,
        dataset_epoch: u64,
        extra_suppressed: bool,
        main_axis_auto: bool,
        policy: MotionPolicy,
    ) -> bool {
        let decision = self.gate.evaluate(SuppressionEvalInput {
            axis: snapshot.axis,
            dataset_epoch,
            explicit_suppressed: extra_suppressed,
            reorder: snapshot.suppression,
            window_viewport_size: None,
            outer_viewport_size: (!main_axis_auto).then_some(snapshot.viewport_rect.size),
            scope_size: snapshot.viewport_rect.size,
            main_axis_auto,
            scroll_offset: snapshot.scroll_offset,
            scroll_ratio: None,
            policy,
        });

        let mut opts = self.options;
        opts.axis = snapshot.axis;

        if decision.should_snap {
            self.state.snap_baseline(&snapshot.items);
        } else {
            self.state.reconcile(&snapshot.items, opts, policy);
        }

        self.last_suppressed = decision.should_snap;

        self.state.is_animating()
    }

    /// 显式立即瞬切同步基线（0ms，清除所有活跃与退场条目）。
    pub fn snap_baseline(&mut self, items: &[LayoutItemSnapshot]) {
        self.state.snap_baseline(items);
        self.gate.mark_initialized();
        self.last_suppressed = true;
    }

    /// 按帧步进所有活跃 FLIP 过渡与退场项（热路径零堆分配，收敛帧精确返回 `converged_this_frame`）。
    pub fn step(&mut self, dt_secs: f32, policy: MotionPolicy) -> LayoutTransitionStepResult {
        self.state.step(dt_secs, policy)
    }

    /// 当前是否存在未收敛的活跃过渡或退场项。
    #[must_use]
    pub fn is_animating(&self) -> bool {
        self.state.is_animating()
    }

    /// 最近一次 `reconcile` 是否命中了抑制/瞬切条件。
    #[must_use]
    pub const fn was_suppressed(&self) -> bool {
        self.last_suppressed
    }

    /// 当前活跃重排/入场条目数（严格 `<= MAX_ANIMATED_ITEMS`）。
    #[must_use]
    pub fn active_item_count(&self) -> usize {
        self.state.active_item_count()
    }

    /// 当前活跃退场条目数。
    #[must_use]
    pub fn exiting_item_count(&self) -> usize {
        self.state.exiting_item_count()
    }

    /// 返回当前正在退场的条目迭代器。
    pub fn exiting_items(&self) -> impl Iterator<Item = ExitingLayoutItem> + '_ {
        self.state.exiting_items()
    }

    /// 查询指定稳定业务键在当前帧的视觉逆变换与不透明度。
    #[must_use]
    pub fn item_transform(&self, item_key: u64) -> Option<LayoutItemTransform> {
        self.state.item_transform(item_key)
    }

    /// 查询指定稳定业务键的当前过渡类型。
    #[must_use]
    pub fn item_transition_kind(&self, item_key: u64) -> Option<LayoutTransitionKind> {
        self.state.item_transition_kind(item_key)
    }

    /// 在 `SceneCollector` 中为单个条目施加纯视觉 FLIP `GpuTransform` 与 `Opacity`（恒等态零注入）。
    pub fn emit_item_with_transform(
        collector: &mut SceneCollector,
        item_rect: Rect,
        transform: Option<LayoutItemTransform>,
        emit: impl FnOnce(&mut SceneCollector),
    ) {
        let Some(tr) = transform.filter(|t| !t.is_identity()) else {
            emit(collector);
            return;
        };
        let pushed_spatial = !tr.is_spatial_identity();
        let pushed_opacity = (tr.opacity - 1.0).abs() > 1e-4;
        if pushed_spatial {
            let affine = tr.to_affine_around_rect(item_rect);
            collector.push_transform(GpuTransform::from_affine(affine));
        }
        if pushed_opacity {
            collector.push_opacity(tr.opacity);
        }
        emit(collector);
        if pushed_opacity {
            collector.pop_opacity();
        }
        if pushed_spatial {
            collector.pop_transform();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reorder::{DropPlacement, ReorderAxis, ReorderDragSession, ReorderDropTarget};
    use crate::reorderable_list::{ReorderDirection, ReorderableListController};
    use unbound_anim::{CategoryMotionPolicy, MotionCategory};

    fn item(key: u64, y: f32) -> LayoutItemSnapshot {
        LayoutItemSnapshot::new(key, Rect::new(0.0, y, 200.0, 32.0), true)
    }

    fn snap(items: Vec<LayoutItemSnapshot>) -> WidgetLayoutTransitionSnapshot {
        WidgetLayoutTransitionSnapshot {
            viewport_rect: Rect::new(0.0, 0.0, 200.0, 320.0),
            scroll_offset: Vec2::ZERO,
            axis: LayoutTransitionAxis::Vertical,
            items,
            suppression: ReorderSuppressionSignal::none(),
        }
    }

    #[test]
    fn stable_keys_are_deterministic_and_disambiguate_duplicates() {
        let k1 = stable_layout_item_key("list_box", "alpha");
        let k2 = stable_layout_item_key("list_box", "alpha");
        let k3 = stable_layout_item_key("grid_view", "alpha");
        assert_eq!(k1, k2);
        assert_ne!(k1, 0);
        assert_ne!(k1, k3);

        let labels = vec!["Item".to_owned(), "Item".to_owned(), "Other".to_owned()];
        let keys = stable_layout_item_keys_from_labels("repeater", &labels);
        assert_eq!(keys.len(), 3);
        assert_ne!(keys[0], keys[1]);
        assert_ne!(keys[1], keys[2]);
    }

    #[test]
    fn programmatic_reorder_animates_and_policy_disable_snaps() {
        let mut ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let policy = MotionPolicy::normal();
        let ka = stable_layout_item_key("list", "a");
        let kb = stable_layout_item_key("list", "b");

        assert!(!ctrl.reconcile(&snap(vec![item(ka, 0.0), item(kb, 32.0)]), 0, false, policy));
        assert!(ctrl.reconcile(&snap(vec![item(kb, 0.0), item(ka, 32.0)]), 0, false, policy));
        assert!(ctrl.is_animating());
        let tr = ctrl.item_transform(ka).expect("item a should animate");
        assert!(tr.offset_y < -10.0);

        // 关闭 LayoutTransition 分类时 0ms 瞬切
        let mut cats = [CategoryMotionPolicy::normal(); 5];
        cats[MotionCategory::LayoutTransition.index()].enabled = false;
        let disabled = MotionPolicy::with_categories(true, false, 1.0, cats);
        assert!(!ctrl.reconcile(
            &snap(vec![item(ka, 0.0), item(kb, 32.0)]),
            0,
            false,
            disabled,
        ));
        assert!(!ctrl.is_animating());
        assert!(ctrl.was_suppressed());
    }

    #[test]
    fn scroll_change_suppresses_flip_without_false_trigger() {
        let mut ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let policy = MotionPolicy::normal();
        let ka = stable_layout_item_key("vgrid", "a");
        let kb = stable_layout_item_key("vgrid", "b");

        let s0 = snap(vec![item(ka, 0.0), item(kb, 32.0)]);
        assert!(!ctrl.reconcile(&s0, 0, false, policy));

        let mut s1 = snap(vec![item(ka, 0.0), item(kb, 32.0)]);
        s1.scroll_offset = Vec2::new(0.0, 96.0);
        assert!(!ctrl.reconcile(&s1, 0, false, policy));
        assert!(ctrl.was_suppressed());
        assert!(!ctrl.is_animating());
    }

    #[test]
    fn adr0125_drag_session_and_drop_commit_suppress_flip() {
        let mut ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let policy = MotionPolicy::normal();
        let ka = stable_layout_item_key("lb", "a");
        let kb = stable_layout_item_key("lb", "b");

        assert!(!ctrl.reconcile(&snap(vec![item(ka, 0.0), item(kb, 32.0)]), 0, false, policy));

        let mut session = ReorderDragSession::new(ReorderAxis::Vertical);
        session.begin_press_at("a", Vec2::new(10.0, 10.0), 1_000);
        let _ = session.update_pointer_at(Vec2::new(10.0, 48.0), 1_060);
        session.set_drop_target(Some(ReorderDropTarget::new("b", DropPlacement::After)));
        assert!(session.is_dragging());

        // 拖拽过程中强制抑制
        let mut dragging_snap = snap(vec![item(kb, 0.0), item(ka, 32.0)]);
        dragging_snap.suppression = ReorderSuppressionSignal::from_drag_session(&session, 0);
        assert!(!ctrl.reconcile(&dragging_snap, 0, false, policy));
        assert!(ctrl.was_suppressed());
        assert!(!ctrl.is_animating());

        // 落位提交帧（DragFinish::Drop）同帧 0ms 瞬切，不回放动画
        let _ = session.finish_pointer_up_at(1_180);
        assert!(!session.is_dragging());
        assert_eq!(session.drop_commit_revision(), 1);
        let mut drop_snap = snap(vec![item(kb, 0.0), item(ka, 32.0)]);
        drop_snap.suppression = ReorderSuppressionSignal::from_drag_session(&session, 0);
        assert!(!ctrl.reconcile(&drop_snap, 0, false, policy));
        assert!(ctrl.was_suppressed());
        assert!(!ctrl.is_animating());
    }

    #[test]
    fn adr0122_reorderable_list_keyboard_and_drag_commit_suppress_flip() {
        let mut ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let policy = MotionPolicy::normal();
        let ka = 101_u64;
        let kb = 202_u64;

        assert!(!ctrl.reconcile(&snap(vec![item(ka, 0.0), item(kb, 32.0)]), 0, false, policy));

        let mut list_ctrl = ReorderableListController::new();
        let outcome = list_ctrl.move_in_direction(ka, "Alpha", &[ka, kb], ReorderDirection::Down);
        assert!(outcome.moved.is_some());
        assert_eq!(list_ctrl.reorder_commit_revision(), 1);

        let mut after_snap = snap(vec![item(kb, 0.0), item(ka, 32.0)]);
        after_snap.suppression = ReorderSuppressionSignal::from_reorderable_list(&list_ctrl);
        assert!(!ctrl.reconcile(&after_snap, 0, false, policy));
        assert!(ctrl.was_suppressed());
        assert!(!ctrl.is_animating());
    }

    #[test]
    fn suppression_tracker_suppresses_commit_frame_only_once() {
        let mut tracker = ReorderSuppressionTracker::new();
        assert!(!tracker.should_suppress(ReorderSuppressionSignal::new(false, 0)));
        assert!(tracker.should_suppress(ReorderSuppressionSignal::new(true, 0)));
        // 落位提交帧：active_drag = false，commit_revision 0 -> 1
        assert!(tracker.should_suppress(ReorderSuppressionSignal::new(false, 1)));
        // 下一帧稳定后自动解除抑制，允许后续程序化排序/过滤播放 FLIP
        assert!(!tracker.should_suppress(ReorderSuppressionSignal::new(false, 1)));
    }

    #[test]
    fn all_builtin_collection_table_tree_and_search_widgets_drive_flip_snapshots() {
        use crate::adaptive_grid_view::AdaptiveGridViewDesc;
        use crate::autocomplete::AutoCompleteDesc;
        use crate::column_header_bar::{
            ColumnHeaderBarDesc, ColumnHeaderBarState, ColumnHeaderSpec,
        };
        use crate::command_palette::{Command, CommandPaletteDesc, CommandPaletteState};
        use crate::data_grid::DataGridDesc;
        use crate::excel_column_filter_table::{ExcelColumnFilterTableDesc, ExcelFilterColumn};
        use crate::generic_data_table::{
            DataColumnSpec, GenericDataTableDesc, GenericDataTableState,
        };
        use crate::grid_view::GridViewDesc;
        use crate::items_repeater::ItemsRepeaterDesc;
        use crate::items_view::ItemsViewDesc;
        use crate::list_box::{ListBoxDesc, ListBoxItem, ListBoxState};
        use crate::rich_suggest_box::RichSuggestBoxDesc;
        use crate::search_box::{ResolvedSearchItem, SearchBoxDesc, SearchItem};
        use crate::table::{ColumnSpec, TableDesc, TableState};
        use crate::toast::{TOAST_STACK_EXCLUDES_LAYOUT_TRANSITION, ToastStack};
        use crate::tree_table::{TreeTableDesc, TreeTableRow, TreeTableState};
        use crate::tree_view::{TreeViewDesc, TreeViewRow, TreeViewState};
        use crate::virtual_grid::{VirtualGridDesc, VirtualGridState};
        use crate::virtual_masonry::{VirtualMasonryDesc, VirtualMasonryState};
        use unbound_world::TreeRow;

        let policy = MotionPolicy::normal();
        let rect = Rect::new(0.0, 0.0, 400.0, 240.0);

        // 1. ListBox 程序化排序触发 FLIP
        let mut ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let lb_state = ListBoxState::new();
        let lb1 = ListBoxDesc::from_items(
            rect,
            vec![
                ListBoxItem::new("Alpha").with_id("id_a"),
                ListBoxItem::new("Beta").with_id("id_b"),
            ],
        );
        let lb2 = ListBoxDesc::from_items(
            rect,
            vec![
                ListBoxItem::new("Beta").with_id("id_b"),
                ListBoxItem::new("Alpha").with_id("id_a"),
            ],
        );
        assert!(!ctrl.reconcile(
            &lb1.layout_transition_snapshot(Some(&lb_state)),
            0,
            false,
            policy
        ));
        assert!(ctrl.reconcile(
            &lb2.layout_transition_snapshot(Some(&lb_state)),
            0,
            false,
            policy
        ));

        // 2. ColumnHeaderBar 横向列序变更触发 FLIP
        let mut ch_ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Horizontal);
        let ch_state = ColumnHeaderBarState::new();
        let ch1 = ColumnHeaderBarDesc::new(
            Rect::new(0.0, 0.0, 300.0, 32.0),
            vec![
                ColumnHeaderSpec::new("Name", 120.0).with_id("col_name"),
                ColumnHeaderSpec::new("Size", 80.0).with_id("col_size"),
            ],
        );
        let ch2 = ColumnHeaderBarDesc::new(
            Rect::new(0.0, 0.0, 300.0, 32.0),
            vec![
                ColumnHeaderSpec::new("Size", 80.0).with_id("col_size"),
                ColumnHeaderSpec::new("Name", 120.0).with_id("col_name"),
            ],
        );
        assert!(!ch_ctrl.reconcile(
            &ch1.layout_transition_snapshot(Some(&ch_state)),
            0,
            false,
            policy
        ));
        assert!(ch_ctrl.reconcile(
            &ch2.layout_transition_snapshot(Some(&ch_state)),
            0,
            false,
            policy
        ));

        // 3. GridView / ItemsView / ItemsRepeater / AdaptiveGridView
        let mut gv_ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let gv = GridViewDesc::new(rect, 2, 2);
        assert!(!gv_ctrl.reconcile(
            &gv.layout_transition_snapshot_with_keys(&[1, 2, 3, 4]),
            0,
            false,
            policy
        ));
        assert!(gv_ctrl.reconcile(
            &gv.layout_transition_snapshot_with_keys(&[4, 3, 2, 1]),
            0,
            false,
            policy
        ));

        let mut iv_ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let iv_list = ItemsViewDesc::new(rect, 4);
        let iv_grid = ItemsViewDesc::new(rect, 4).grid(2);
        assert!(!iv_ctrl.reconcile(
            &iv_list.layout_transition_snapshot_with_keys(&[1, 2, 3, 4]),
            0,
            false,
            policy
        ));
        assert!(iv_ctrl.reconcile(
            &iv_grid.layout_transition_snapshot_with_keys(&[1, 2, 3, 4]),
            0,
            false,
            policy
        ));

        let mut ir_ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let ir1 = ItemsRepeaterDesc::new(rect, vec!["A".into(), "B".into()]);
        let ir2 = ItemsRepeaterDesc::new(rect, vec!["B".into(), "A".into()]);
        assert!(!ir_ctrl.reconcile(&ir1.layout_transition_snapshot(), 0, false, policy));
        assert!(ir_ctrl.reconcile(&ir2.layout_transition_snapshot(), 0, false, policy));

        let mut ag_ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let ag1 = AdaptiveGridViewDesc::new(rect, vec!["A".into(), "B".into(), "C".into()])
            .with_desired_width(180.0);
        let ag2 = AdaptiveGridViewDesc::new(rect, vec!["A".into(), "B".into(), "C".into()])
            .with_desired_width(90.0);
        assert!(!ag_ctrl.reconcile(&ag1.layout_transition_snapshot(), 0, false, policy));
        assert!(ag_ctrl.reconcile(&ag2.layout_transition_snapshot(), 0, false, policy));

        // 4. VirtualGrid & VirtualMasonry（高速滚动不误触，程序化重排平滑过渡）
        let mut vg_ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let vg_desc = VirtualGridDesc::new(rect, 200);
        let mut vg_state = VirtualGridState::new();
        let keys_a: Vec<u64> = (1..=200).collect();
        let mut keys_b = keys_a.clone();
        keys_b.swap(0, 1);
        assert!(!vg_ctrl.reconcile(
            &vg_desc.layout_transition_snapshot_with_keys(&vg_state, &keys_a),
            0,
            false,
            policy
        ));
        assert!(vg_ctrl.reconcile(
            &vg_desc.layout_transition_snapshot_with_keys(&vg_state, &keys_b),
            0,
            false,
            policy
        ));
        // 高速滚动自动抑制不误触
        vg_state.scroll_by(480.0, &vg_desc);
        assert!(!vg_ctrl.reconcile(
            &vg_desc.layout_transition_snapshot_with_keys(&vg_state, &keys_b),
            0,
            false,
            policy
        ));
        assert!(vg_ctrl.was_suppressed());

        let mut vm_ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let vm1 = VirtualMasonryDesc::new(rect, 2).item_count(6);
        let vm2 = VirtualMasonryDesc::new(rect, 3).item_count(6);
        let vm_state = VirtualMasonryState::new();
        let vm_keys = [101, 102, 103, 104, 105, 106];
        assert!(!vm_ctrl.reconcile(
            &vm1.layout_transition_snapshot_with_keys(&vm_state, &vm_keys),
            0,
            false,
            policy
        ));
        assert!(vm_ctrl.reconcile(
            &vm2.layout_transition_snapshot_with_keys(&vm_state, &vm_keys),
            0,
            false,
            policy
        ));

        // 5. Table / DataGrid / GenericDataTable / ExcelColumnFilterTable
        let mut tb_ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let tb = TableDesc::new(rect, vec![ColumnSpec::new("Name", 200.0)]);
        let mut tb_state = TableState::new();
        tb_state.set_row_count(4);
        assert!(!tb_ctrl.reconcile(
            &tb.layout_transition_snapshot_with_keys(&tb_state, &[10, 20, 30, 40]),
            0,
            false,
            policy
        ));
        assert!(tb_ctrl.reconcile(
            &tb.layout_transition_snapshot_with_keys(&tb_state, &[40, 30, 20, 10]),
            0,
            false,
            policy
        ));

        let mut dg_ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let mut dg1 = DataGridDesc::new(rect, (0, 0), false);
        dg1.cells = vec![vec!["Row1".into()], vec!["Row2".into()]];
        let mut dg2 = dg1.clone();
        dg2.cells.reverse();
        assert!(!dg_ctrl.reconcile(&dg1.layout_transition_snapshot(0.0), 0, false, policy));
        assert!(dg_ctrl.reconcile(&dg2.layout_transition_snapshot(0.0), 0, false, policy));

        let mut gdt_ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let gdt_state = GenericDataTableState::default();
        let mut gdt1 =
            GenericDataTableDesc::new(rect, vec![DataColumnSpec::new("name", "Name", 160.0)], 8);
        gdt1.rows = vec![vec!["Alpha".into()], vec!["Beta".into()]];
        let mut gdt2 = gdt1.clone();
        gdt2.rows.reverse();
        assert!(!gdt_ctrl.reconcile(
            &gdt1.layout_transition_snapshot(&gdt_state),
            0,
            false,
            policy
        ));
        assert!(gdt_ctrl.reconcile(
            &gdt2.layout_transition_snapshot(&gdt_state),
            0,
            false,
            policy
        ));

        let mut ecft_ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let ecft1 = ExcelColumnFilterTableDesc::new(rect)
            .with_columns(vec![ExcelFilterColumn::new("Col")])
            .with_rows(vec![vec!["X".into()], vec!["Y".into()]]);
        let ecft2 = ExcelColumnFilterTableDesc::new(rect)
            .with_columns(vec![ExcelFilterColumn::new("Col")])
            .with_rows(vec![vec!["Y".into()], vec!["X".into()]]);
        assert!(!ecft_ctrl.reconcile(&ecft1.layout_transition_snapshot(), 0, false, policy));
        assert!(ecft_ctrl.reconcile(&ecft2.layout_transition_snapshot(), 0, false, policy));

        // 6. TreeView & TreeTable
        let mut tv_ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let tv_desc = TreeViewDesc::new(rect);
        let tv_state = TreeViewState::new(28.0);
        let make_tree_row = |id: u64, y: f32| TreeViewRow {
            row: TreeRow {
                id,
                logical_id: id,
                depth: 0,
                has_children: false,
                expanded: false,
                is_loaded: true,
                is_loading: false,
            },
            item: 0,
            rect: Rect::new(0.0, y, 400.0, 28.0),
        };
        assert!(!tv_ctrl.reconcile(
            &tv_desc.layout_transition_snapshot(
                &tv_state,
                &[make_tree_row(1, 0.0), make_tree_row(2, 28.0)]
            ),
            0,
            false,
            policy,
        ));
        assert!(tv_ctrl.reconcile(
            &tv_desc.layout_transition_snapshot(
                &tv_state,
                &[make_tree_row(2, 0.0), make_tree_row(1, 28.0)]
            ),
            0,
            false,
            policy,
        ));

        let mut tt_ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let tt_state = TreeTableState::new();
        let tt1 = TreeTableDesc::new(rect, vec![ColumnSpec::new("Node", 200.0)]).with_rows(vec![
            TreeTableRow {
                id: 1,
                depth: 0,
                has_children: false,
                cells: vec!["A".into()],
            },
            TreeTableRow {
                id: 2,
                depth: 0,
                has_children: false,
                cells: vec!["B".into()],
            },
        ]);
        let tt2 = TreeTableDesc::new(rect, vec![ColumnSpec::new("Node", 200.0)]).with_rows(vec![
            TreeTableRow {
                id: 2,
                depth: 0,
                has_children: false,
                cells: vec!["B".into()],
            },
            TreeTableRow {
                id: 1,
                depth: 0,
                has_children: false,
                cells: vec!["A".into()],
            },
        ]);
        assert!(!tt_ctrl.reconcile(&tt1.layout_transition_snapshot(&tt_state), 0, false, policy));
        assert!(tt_ctrl.reconcile(&tt2.layout_transition_snapshot(&tt_state), 0, false, policy));

        // 7. CommandPalette / SearchBox / RichSuggestBox / AutoComplete
        let mut cp_ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let cp_desc = CommandPaletteDesc::new(rect);
        let mut cp_state = CommandPaletteState::new(vec![
            Command::new(1, "Open File", "File"),
            Command::new(2, "Save All", "File"),
            Command::new(3, "Close Tab", "File"),
        ]);
        assert!(!cp_ctrl.reconcile(
            &cp_desc.layout_transition_snapshot(&cp_state),
            0,
            false,
            policy
        ));
        cp_state.set_query("save");
        assert!(cp_ctrl.reconcile(
            &cp_desc.layout_transition_snapshot(&cp_state),
            0,
            false,
            policy
        ));

        let mut sb_ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let sb_desc = SearchBoxDesc::new(Rect::new(0.0, 0.0, 260.0, 32.0));
        let dd = Rect::new(0.0, 36.0, 260.0, 120.0);
        let res1 = vec![
            ResolvedSearchItem {
                item: SearchItem::new("s1", "Alpha"),
                title_char_ranges: vec![],
                score: 10,
                is_history: false,
            },
            ResolvedSearchItem {
                item: SearchItem::new("s2", "Beta"),
                title_char_ranges: vec![],
                score: 5,
                is_history: false,
            },
        ];
        let res2 = vec![res1[1].clone(), res1[0].clone()];
        assert!(!sb_ctrl.reconcile(
            &sb_desc.layout_transition_snapshot(&res1, dd, 32.0, 0.0),
            0,
            false,
            policy
        ));
        assert!(sb_ctrl.reconcile(
            &sb_desc.layout_transition_snapshot(&res2, dd, 32.0, 0.0),
            0,
            false,
            policy
        ));

        let mut rsb_ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let rsb_desc = RichSuggestBoxDesc::new(Rect::new(0.0, 0.0, 260.0, 32.0), "Mention…");
        let r1 = vec![SearchItem::new("u1", "Alice"), SearchItem::new("u2", "Bob")];
        let r2 = vec![SearchItem::new("u2", "Bob"), SearchItem::new("u1", "Alice")];
        assert!(!rsb_ctrl.reconcile(
            &rsb_desc.layout_transition_snapshot(&r1, dd, 32.0, 0.0),
            0,
            false,
            policy
        ));
        assert!(rsb_ctrl.reconcile(
            &rsb_desc.layout_transition_snapshot(&r2, dd, 32.0, 0.0),
            0,
            false,
            policy
        ));

        let mut ac_ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let mut ac1 = AutoCompleteDesc::new(Rect::new(0.0, 0.0, 220.0, 32.0), "a", 2);
        ac1.open = true;
        ac1.suggestions = vec!["Apple".into(), "Apricot".into()];
        let mut ac2 = ac1.clone();
        ac2.suggestions.reverse();
        assert!(!ac_ctrl.reconcile(&ac1.layout_transition_snapshot(28.0), 0, false, policy));
        assert!(ac_ctrl.reconcile(&ac2.layout_transition_snapshot(28.0), 0, false, policy));

        // 8. ToastStack 显式排除 FLIP
        const { assert!(TOAST_STACK_EXCLUDES_LAYOUT_TRANSITION) };
        assert!(!ToastStack::uses_layout_transition());
    }

    #[test]
    fn keyless_widgets_never_fallback_to_visual_index_keys() {
        use crate::data_grid::DataGridDesc;
        use crate::grid_view::GridViewDesc;
        use crate::items_view::ItemsViewDesc;
        use crate::table::{ColumnSpec, TableDesc, TableState};
        use crate::virtual_grid::{VirtualGridDesc, VirtualGridState};
        use crate::virtual_masonry::{VirtualMasonryDesc, VirtualMasonryState};

        let rect = Rect::new(0.0, 0.0, 320.0, 240.0);

        let gv = GridViewDesc::new(rect, 2, 2);
        assert!(
            gv.layout_transition_snapshot_with_keys(&[])
                .items
                .is_empty()
        );

        let iv = ItemsViewDesc::new(rect, 4);
        assert!(
            iv.layout_transition_snapshot_with_keys(&[])
                .items
                .is_empty()
        );

        let tb = TableDesc::new(rect, vec![ColumnSpec::new("Name", 200.0)]);
        let mut tb_state = TableState::new();
        tb_state.set_row_count(4);
        assert!(
            tb.layout_transition_snapshot_with_keys(&tb_state, &[])
                .items
                .is_empty()
        );

        let vg = VirtualGridDesc::new(rect, 20);
        let vg_state = VirtualGridState::new();
        assert!(vg.layout_transition_snapshot(&vg_state).items.is_empty());

        let vm = VirtualMasonryDesc::new(rect, 2).item_count(6);
        let vm_state = VirtualMasonryState::new();
        assert!(
            vm.layout_transition_snapshot_with_keys(&vm_state, &[])
                .items
                .is_empty()
        );

        let dg = DataGridDesc::new(rect, (0, 0), false);
        assert!(dg.layout_transition_snapshot(0.0).items.is_empty());
    }

    #[test]
    fn stable_key_pair_and_path_normalization_are_deterministic() {
        let a = stable_layout_item_key_pair("bdd", "seg:0", "/workspace/src");
        let b = stable_layout_item_key_pair("bdd", "seg:0", "/workspace/src");
        let c = stable_layout_item_key_pair("bdd", "seg:1", "/workspace/src");
        let d = stable_layout_item_key_pair("bdd", "seg:", "0/workspace/src");
        assert_eq!(a, b);
        assert_ne!(a, 0);
        assert_ne!(a, c);
        assert_ne!(a, d);

        assert_eq!(
            normalize_path_for_layout_key(r" C:\Users\dev\\docs\ "),
            "C:/Users/dev/docs"
        );
        assert_eq!(normalize_path_for_layout_key("C:\\"), "C:/");
        assert_eq!(normalize_path_for_layout_key("/"), "/");
        assert_eq!(
            normalize_path_for_layout_key(r#"\\server\share\"#),
            "//server/share"
        );
    }

    #[test]
    fn tier_b_widgets_implement_ui_widget_layout_transition_snapshot() {
        use crate::ergonomics::UiWidget;
        use crate::grid_view::GridViewDesc;
        use crate::items_view::ItemsViewDesc;
        use crate::rich_suggest_box::RichSuggestBoxDesc;
        use crate::search_box::{SearchBoxState, SearchItem};
        use crate::table::{ColumnSpec, TableDesc, TableState};
        use crate::virtual_grid::{VirtualGridDesc, VirtualGridState};
        use crate::virtual_masonry::{VirtualMasonryDesc, VirtualMasonryState};

        let rect = Rect::new(0.0, 0.0, 320.0, 220.0);
        let viewport = Rect::new(0.0, 0.0, 800.0, 600.0);

        let gv = GridViewDesc::new(rect, 2, 2).with_item_keys(vec![11, 22, 33, 44]);
        let gv_snap = UiWidget::layout_transition_snapshot(&gv, rect, &None)
            .expect("GridViewDesc UiWidget snapshot");
        assert_eq!(gv_snap.items.len(), 4);
        assert_eq!(gv_snap.items[0].key, 11);

        let iv = ItemsViewDesc::new(rect, 3).with_item_keys(vec![101, 102, 103]);
        let iv_snap = UiWidget::layout_transition_snapshot(&iv, rect, &None)
            .expect("ItemsViewDesc UiWidget snapshot");
        assert_eq!(iv_snap.items.len(), 3);
        assert_eq!(iv_snap.items[2].key, 103);

        let tb = TableDesc::new(rect, vec![ColumnSpec::new("Name", 160.0)])
            .with_row_keys(vec![201, 202, 203]);
        let mut tb_state = TableState::new();
        tb_state.set_row_count(3);
        let tb_snap = UiWidget::layout_transition_snapshot(&tb, rect, &tb_state)
            .expect("TableDesc UiWidget snapshot");
        assert_eq!(tb_snap.items.len(), 3);
        assert_eq!(tb_snap.items[1].key, 202);

        let vg = VirtualGridDesc::new(rect, 4).with_item_keys(vec![301, 302, 303, 304]);
        let vg_state = VirtualGridState::new();
        let vg_snap = UiWidget::layout_transition_snapshot(&vg, rect, &vg_state)
            .expect("VirtualGridDesc UiWidget snapshot");
        assert_eq!(vg_snap.items.len(), 4);
        assert_eq!(vg_snap.items[0].key, 301);

        let vm = VirtualMasonryDesc::new(rect, 2)
            .item_count(4)
            .with_item_keys(vec![401, 402, 403, 404]);
        let vm_state = VirtualMasonryState::new();
        let vm_snap = UiWidget::layout_transition_snapshot(&vm, rect, &vm_state)
            .expect("VirtualMasonryDesc UiWidget snapshot");
        assert_eq!(vm_snap.items.len(), 4);
        assert_eq!(vm_snap.items[3].key, 404);

        let rsb = RichSuggestBoxDesc::new(Rect::new(20.0, 20.0, 240.0, 36.0), "Mention...")
            .with_text("Hi @a")
            .with_items(vec![
                SearchItem::new("u1", "Alice"),
                SearchItem::new("u2", "Bob"),
            ])
            .with_viewport(Some(viewport));
        let mut rsb_state = SearchBoxState::new();
        assert!(
            rsb.overlay_layout_transition_snapshot(0x7001, &rsb_state, viewport)
                .is_none(),
            "closed RichSuggestBox must return None overlay snapshot"
        );
        rsb_state.open = true;
        let rsb_snap = UiWidget::layout_transition_snapshot(&rsb, rsb.rect, &rsb_state)
            .expect("RichSuggestBoxDesc UiWidget snapshot");
        assert_eq!(rsb_snap.items.len(), 1);
        let rsb_ov = rsb
            .overlay_layout_transition_snapshot(0x7001, &rsb_state, viewport)
            .expect("open RichSuggestBox overlay snapshot");
        assert_eq!(rsb_ov.snapshot.items.len(), 1);
        assert_eq!(
            rsb_ov.overlay_key,
            crate::rich_suggest_box::rich_suggest_box_overlay_key(0x7001)
        );
    }

    #[test]
    fn task_hud_snapshot_supports_add_remove_reorder_and_collapse_suppression() {
        use crate::task_hud::{TaskActivityItem, TaskHudDesc};

        let policy = MotionPolicy::normal();
        let hud_rect = Rect::new(800.0, 400.0, 340.0, 238.0);
        let t1 = TaskActivityItem::new(10, "Build", 0.3);
        let t2 = TaskActivityItem::new(20, "Upload", 0.6);
        let t3 = TaskActivityItem::new(30, "Index", 0.9);

        // 折叠态与空队列均返回 None，遵守关闭/折叠清场契约。
        let collapsed =
            TaskHudDesc::new(hud_rect, vec![t1.clone(), t2.clone()]).with_collapsed(true);
        assert!(collapsed.layout_transition_snapshot().is_none());
        let empty = TaskHudDesc::new(hud_rect, Vec::new());
        assert!(empty.layout_transition_snapshot().is_none());

        // 展开态首帧建基线不触发动画，重排与删除均触发 FLIP。
        let mut ctrl = WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical);
        let expanded_a = TaskHudDesc::new(hud_rect, vec![t1.clone(), t2.clone(), t3.clone()]);
        let snap_a = expanded_a
            .layout_transition_snapshot()
            .expect("expanded TaskHud snapshot");
        assert_eq!(snap_a.items.len(), 3);
        assert!(!ctrl.reconcile(&snap_a, 0, false, policy));

        let expanded_b = TaskHudDesc::new(hud_rect, vec![t3.clone(), t1.clone(), t2.clone()]);
        let snap_b = expanded_b
            .layout_transition_snapshot()
            .expect("reordered TaskHud snapshot");
        assert!(ctrl.reconcile(&snap_b, 0, false, policy));

        // 滚动偏移变化必须抑制 FLIP。
        let mut scrolled = expanded_b.clone();
        scrolled.scroll_offset = 24.0;
        let snap_scrolled = scrolled
            .layout_transition_snapshot()
            .expect("scrolled TaskHud snapshot");
        assert!(!ctrl.reconcile(&snap_scrolled, 0, false, policy));
        assert!(ctrl.was_suppressed());

        // reduced_motion 强制 0ms 瞬切。
        let expanded_c = TaskHudDesc::new(hud_rect, vec![t1, t3]);
        let snap_c = expanded_c
            .layout_transition_snapshot()
            .expect("reduced TaskHud snapshot");
        assert!(!ctrl.reconcile(&snap_c, 0, false, MotionPolicy::reduced()));
    }
}
