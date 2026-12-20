//! 延迟交换链重建策略。
//!
//! 在 Windows 上，拖拽窗口边缘会产生大量 `WM_SIZE` 消息。
//! 此处实现的策略决定交换链**何时**跟随窗口尺寸：
//!
//!
//! * **实时模式（默认）。** 针对系统上报的每一个新尺寸重建交换链，
//!   使帧按新分辨率渲染，合成器无需拉伸上一帧。
//! * **延迟模式。** 在尺寸仍在变化时保留已提交尺寸，待尺寸稳定后再重建。
//!   该模式以拉伸帧换取更少的重建次数，适合无法承担每条消息都重建的宿主。
//!
//!
//!
//!
//! 两种模式均绝不阻塞消息循环：尺寸调整仅**记录**新尺寸，实际重建在帧内完成。
//!

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 默认使用的稳定窗口时长：交换链立即跟随窗口尺寸。
///
/// 零表示“完全无稳定等待窗口”：系统上报的每个尺寸都会当场提交。
/// 这正是实时缩放保持锐利、不会出现上一帧拉伸副本的原因。
///
///
pub const DEFAULT_SETTLE: Duration = Duration::ZERO;

/// 延迟模式的稳定等待窗口。
///
/// 120 Hz 下的两帧约为 16 ms：既足以吞并拖拽时的事件风暴，
/// 又短到用户完全察觉不到延迟。
pub const DEFERRED_SETTLE: Duration = Duration::from_millis(16);

/// 物理像素尺寸范围。
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub struct Extent {
    pub width: u32,
    pub height: u32,
}

impl Extent {
    /// 构建尺寸范围。
    #[must_use]
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    /// 当面积为零、无法支撑交换链时返回 `true`。
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// 总像素数量。
    #[must_use]
    pub const fn pixels(self) -> u64 {
        self.width as u64 * self.height as u64
    }
}

/// 平台层针对窗口尺寸变化应采取的动作。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ResizeAction {
    /// 无需操作。
    None,
    /// 按该尺寸重建交换链。
    Recreate(Extent),
}

/// Win32 `WM_SIZING` 拖拽边缘常量。
pub const WIN32_WMSZ_LEFT: usize = 1;
pub const WIN32_WMSZ_RIGHT: usize = 2;
pub const WIN32_WMSZ_TOP: usize = 3;
pub const WIN32_WMSZ_TOPLEFT: usize = 4;
pub const WIN32_WMSZ_TOPRIGHT: usize = 5;
pub const WIN32_WMSZ_BOTTOM: usize = 6;
pub const WIN32_WMSZ_BOTTOMLEFT: usize = 7;
pub const WIN32_WMSZ_BOTTOMRIGHT: usize = 8;

/// Win32 `WM_NCCALCSIZE` 客户区对齐标志位常量（不叠加 `WVR_REDRAW`）。
pub const WIN32_WVR_ALIGNTOP: isize = 0x0010;
pub const WIN32_WVR_ALIGNLEFT: isize = 0x0020;
pub const WIN32_WVR_ALIGNBOTTOM: isize = 0x0040;
pub const WIN32_WVR_ALIGNRIGHT: isize = 0x0080;

const ANCHOR_BIT_RIGHT: u8 = 0b01;
const ANCHOR_BIT_BOTTOM: u8 = 0b10;

/// 拖拽缩放期间保持不动的边缘锚点。
///
/// 拖拽左/上边缘缩放时，窗口左上角原点会随光标移动；此时必须告知 Win32
/// `WM_NCCALCSIZE` 将旧客户区对齐到保持不动的右/下边缘（`WVR_ALIGNRIGHT` /
/// `WVR_ALIGNBOTTOM`），以避免画面随新原点跳变后再回弹抖动。
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ResizeAnchor {
    /// 水平方向固定右边缘（拖拽左边缘缩放时为 `true`）。
    pub align_right: bool,
    /// 垂直方向固定下边缘（拖拽上边缘缩放时为 `true`）。
    pub align_bottom: bool,
}

impl ResizeAnchor {
    /// 空闲或拖拽右/下边缘时的默认锚点（保持左上角不动）。
    pub const NONE: Self = Self {
        align_right: false,
        align_bottom: false,
    };

    /// 构造指定不动边组合的锚点。
    #[must_use]
    pub const fn new(align_right: bool, align_bottom: bool) -> Self {
        Self {
            align_right,
            align_bottom,
        }
    }

    /// 若存在任意非默认不动边（右或下）则返回 `true`。
    #[must_use]
    pub const fn is_active(self) -> bool {
        self.align_right || self.align_bottom
    }

    /// 根据 Win32 `WM_SIZING` 的 `wParam`（`WMSZ_*`）推导不动边锚点。
    ///
    /// 未知取值返回 `None`，避免误覆盖当前有效状态。
    #[must_use]
    pub const fn from_wmsz(edge: usize) -> Option<Self> {
        match edge {
            WIN32_WMSZ_LEFT => Some(Self::new(true, false)),
            WIN32_WMSZ_TOP => Some(Self::new(false, true)),
            WIN32_WMSZ_TOPLEFT => Some(Self::new(true, true)),
            WIN32_WMSZ_TOPRIGHT => Some(Self::new(false, true)),
            WIN32_WMSZ_BOTTOMLEFT => Some(Self::new(true, false)),
            WIN32_WMSZ_RIGHT | WIN32_WMSZ_BOTTOM | WIN32_WMSZ_BOTTOMRIGHT => Some(Self::NONE),
            _ => None,
        }
    }

    /// 映射为 Win32 `WM_NCCALCSIZE` 返回的 `WVR_ALIGN*` 位掩码。
    ///
    /// 仅返回 `WVR_ALIGNRIGHT` / `WVR_ALIGNBOTTOM` 组合，绝不叠加 `WVR_REDRAW`。
    #[must_use]
    pub const fn wvr_align_flags(self) -> isize {
        let mut flags = 0isize;
        if self.align_right {
            flags |= WIN32_WVR_ALIGNRIGHT;
        }
        if self.align_bottom {
            flags |= WIN32_WVR_ALIGNBOTTOM;
        }
        flags
    }

    /// 编码为紧凑位标志，供无锁 `AtomicU8` 跨回调共享。
    #[must_use]
    pub const fn to_bits(self) -> u8 {
        let mut bits = 0u8;
        if self.align_right {
            bits |= ANCHOR_BIT_RIGHT;
        }
        if self.align_bottom {
            bits |= ANCHOR_BIT_BOTTOM;
        }
        bits
    }

    /// 从紧凑位标志解码回 [`ResizeAnchor`]。
    #[must_use]
    pub const fn from_bits(bits: u8) -> Self {
        Self {
            align_right: (bits & ANCHOR_BIT_RIGHT) != 0,
            align_bottom: (bits & ANCHOR_BIT_BOTTOM) != 0,
        }
    }
}

/// 无边框窗口对 `WM_NCCALCSIZE` 的统一处理决策。
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum NcCalcSizeAction {
    /// 透传给默认窗口过程（最小化图标态或带系统原生装饰窗口）。
    PassThrough,
    /// 无边框零非客户区直接返回 `LRESULT(0)`（系统级真全屏或 `wparam == 0`）。
    ReturnZero,
    /// 无边框 `wparam != 0` 时按需钳制最大化工作区，并返回 `wvr_flags`。
    AdjustAndReturn { wvr_flags: isize },
}

/// 判定无边框窗口对 `WM_NCCALCSIZE` 的共享处理策略（主窗口过程与子类化边框共用）。
#[must_use]
pub const fn resolve_nccalcsize_action(
    decorations: bool,
    is_iconic: bool,
    is_fullscreen: bool,
    is_zoomed: bool,
    wparam_non_zero: bool,
    anchor: ResizeAnchor,
) -> NcCalcSizeAction {
    if is_iconic {
        return NcCalcSizeAction::PassThrough;
    }
    if is_fullscreen {
        return NcCalcSizeAction::ReturnZero;
    }
    if decorations {
        return NcCalcSizeAction::PassThrough;
    }
    if !wparam_non_zero {
        return NcCalcSizeAction::ReturnZero;
    }
    let wvr_flags = if is_zoomed {
        0
    } else {
        anchor.wvr_align_flags()
    };
    NcCalcSizeAction::AdjustAndReturn { wvr_flags }
}

/// 计算 `WM_NCCALCSIZE` 阶段用于锁定不动边的 DComp visual 偏移量 `(dx, dy)`。
///
/// 仅当 `anchor.is_active()` 时，按保持不动的右/下边缘分别计算：
/// - `dx = if anchor.align_right { (old_left - new_left) as f32 } else { 0.0 }`
/// - `dy = if anchor.align_bottom { (old_top - new_top) as f32 } else { 0.0 }`
///
/// 当锚点未激活或两轴偏移均为 `0.0` 时返回 `None`，避免无意义 DComp 提交。
#[must_use]
pub fn compute_nccalcsize_anchor_offset(
    anchor: ResizeAnchor,
    old_left: i32,
    old_top: i32,
    new_left: i32,
    new_top: i32,
) -> Option<(f32, f32)> {
    if !anchor.is_active() {
        return None;
    }
    let dx = if anchor.align_right {
        old_left.saturating_sub(new_left) as f32
    } else {
        0.0
    };
    let dy = if anchor.align_bottom {
        old_top.saturating_sub(new_top) as f32
    } else {
        0.0
    };
    if dx == 0.0 && dy == 0.0 {
        None
    } else {
        Some((dx, dy))
    }
}

/// Win32 DirectComposition 轻量回调钩子（保持 `unbound-platform` 与交换链后端解耦）。
pub trait Win32CompositionHook: Send + Sync {
    /// 在 `WM_NCCALCSIZE` 阶段下发用于锁定不动边的 visual 偏移量 `(dx, dy)`。
    fn set_visual_offset(&self, dx: f32, dy: f32);
    /// 在视觉隐身或透明度更新时下发 root visual 不透明度（`0.0..=1.0`）。
    fn set_visual_opacity(&self, opacity: f32);
}

/// 跨 `Window`、`WindowUserData` 与 `FrameHitMetrics` 共享的回调钩子槽。
pub type SharedWin32CompositionHook = Arc<Mutex<Option<Arc<dyn Win32CompositionHook>>>>;

/// 创建空的共享 [`Win32CompositionHook`] 回调槽。
#[must_use]
pub fn new_shared_composition_hook() -> SharedWin32CompositionHook {
    Arc::new(Mutex::new(None))
}

/// 克隆当前已安装的回调钩子，便于在锁外调用以避免重入死锁。
#[must_use]
pub fn load_composition_hook(
    slot: &SharedWin32CompositionHook,
) -> Option<Arc<dyn Win32CompositionHook>> {
    slot.lock().ok().and_then(|guard| guard.clone())
}

/// 更新共享回调槽中的 [`Win32CompositionHook`] 实例。
pub fn store_composition_hook(
    slot: &SharedWin32CompositionHook,
    hook: Option<Arc<dyn Win32CompositionHook>>,
) {
    if let Ok(mut guard) = slot.lock() {
        *guard = hook;
    }
}

/// 追踪窗口尺寸并决定交换链何时跟随重建。
#[derive(Debug)]
pub struct ResizeTracker {
    /// 交换链当前所处的尺寸。
    committed: Extent,
    /// 操作系统最近一次上报的尺寸。
    pending: Extent,
    /// `pending` 首次发生变化的时刻。
    pending_since: Option<Instant>,
    /// 尺寸在提交前必须保持稳定的时长。
    settle: Duration,
    /// 用户正在拖拽窗口边缘时置位。
    dragging: bool,
    /// 当驱动拒绝现有交换链时置位。
    ///
    /// 稳定窗口的存在是为了避免在用户仍在拖拽时频繁重建交换链。
    /// 但一旦驱动返回 `OUT_OF_DATE`，旧链已不可用——继续等待稳定只会让
    /// 窗口多一帧停留在旧分辨率上。
    ///
    forced: bool,
    /// 已提交的重建次数，供诊断使用。
    recreations: u32,
    /// 被吸收而非触发重建的尺寸调整消息数。
    absorbed: u32,
}

impl ResizeTracker {
    /// 为初始尺寸创建追踪器。
    ///
    /// `settle` 为 [`Duration::ZERO`] 时选择实时模式：系统上报的每个尺寸
    /// 立即提交。更大的窗口时长选择延迟模式，等待尺寸稳定后再重建。
    ///
    #[must_use]
    pub fn new(initial: Extent, settle: Duration) -> Self {
        Self {
            committed: initial,
            pending: initial,
            pending_since: None,
            settle,
            dragging: false,
            forced: false,
            recreations: 0,
            absorbed: 0,
        }
    }

    /// 使用默认稳定窗口创建追踪器。
    #[must_use]
    pub fn with_default_settle(initial: Extent) -> Self {
        Self::new(initial, DEFAULT_SETTLE)
    }

    /// 交换链当前所处的尺寸。
    #[must_use]
    pub const fn committed(&self) -> Extent {
        self.committed
    }

    /// 窗口当前实际尺寸。
    #[must_use]
    pub const fn pending(&self) -> Extent {
        self.pending
    }

    /// 当交换链与窗口尺寸不一致时返回 `true`。
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.pending != self.committed
    }

    /// 交换链重建次数。
    #[must_use]
    pub const fn recreations(&self) -> u32 {
        self.recreations
    }

    /// 被吸收合并的尺寸调整消息数。
    #[must_use]
    pub const fn absorbed(&self) -> u32 {
        self.absorbed
    }

    /// 用户开始拖拽窗口边缘。
    pub fn on_drag_started(&mut self) {
        self.dragging = true;
    }

    /// 用户结束拖拽窗口边缘。
    ///
    /// 立即提交挂起尺寸：用户期望在松手的瞬间窗口即匹配内容。
    ///
    pub fn on_drag_ended(&mut self) -> ResizeAction {
        self.dragging = false;
        self.commit()
    }

    /// 记录新的窗口尺寸。
    pub fn on_resized(&mut self, extent: Extent, now: Instant) -> ResizeAction {
        if extent.is_empty() {
            // 最小化窗口会上报零尺寸。为其重建交换链是非法的，因此忽略该尺寸
            // 直至窗口恢复。
            return ResizeAction::None;
        }
        let fresh = extent != self.pending;
        if fresh {
            self.pending = extent;
            self.pending_since = Some(now);
        }
        if self.settle.is_zero() {
            // 实时模式：交换链立即跟随窗口尺寸。因此拖拽期间绝不会出现上一帧的
            // 拉伸副本，即使在边缘拖拽过程中尺寸也会立即提交。
            //
            //
            return self.commit();
        }
        if fresh && extent != self.committed {
            self.absorbed += 1;
        }
        if self.dragging {
            // 拖拽期间交换链保持原尺寸不变。
            return ResizeAction::None;
        }
        // 尺寸可能已经稳定：即使操作系统重复上报相同尺寸，稳定计时器仍继续计时。
        //
        self.poll(now)
    }

    /// 将交换链标记为已过期（out of date）。
    ///
    /// 驱动已拒绝旧交换链，因此绕过稳定窗口：下一次 [`ResizeTracker::poll`]
    /// 将立即提交重建。
    ///
    /// 否则窗口会一直维持旧分辨率，直到用户停止拖拽并熬过稳定窗口——
    /// 而这期间的每一帧都会反复上报 `ERROR_OUT_OF_DATE_KHR`。
    ///
    pub fn mark_out_of_date(&mut self, extent: Extent) {
        if extent.is_empty() {
            return;
        }
        if extent != self.pending {
            if extent != self.committed {
                self.absorbed += 1;
            }
            self.pending = extent;
        }
        self.forced = true;
        self.pending_since = Some(Instant::now());
    }

    /// 检查挂起尺寸是否已稳定并需要提交重建。
    pub fn poll(&mut self, now: Instant) -> ResizeAction {
        if !self.is_dirty() {
            self.forced = false;
            return ResizeAction::None;
        }
        if self.settle.is_zero() {
            // 实时模式：无需任何等待，拖拽也绝不会冻结已提交尺寸。
            //
            return self.commit();
        }
        if self.dragging {
            return ResizeAction::None;
        }
        if self.forced {
            // 驱动已拒绝旧链：立即重建。
            return self.commit();
        }
        let Some(since) = self.pending_since else {
            return ResizeAction::None;
        };
        if now.duration_since(since) < self.settle {
            return ResizeAction::None;
        }
        self.commit()
    }

    /// 提交挂起的尺寸。
    fn commit(&mut self) -> ResizeAction {
        if self.pending == self.committed {
            self.forced = false;
            return ResizeAction::None;
        }
        self.committed = self.pending;
        self.pending_since = None;
        self.forced = false;
        self.recreations += 1;
        ResizeAction::Recreate(self.committed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn extent(w: u32, h: u32) -> Extent {
        Extent::new(w, h)
    }

    #[test]
    fn a_quiet_window_never_recreates_the_swapchain() {
        let mut tracker = ResizeTracker::with_default_settle(extent(800, 600));
        let now = Instant::now();
        assert_eq!(
            tracker.on_resized(extent(800, 600), now),
            ResizeAction::None
        );
        assert_eq!(
            tracker.poll(now + Duration::from_millis(100)),
            ResizeAction::None
        );
        assert_eq!(tracker.recreations(), 0);
    }

    /// 实时模式为默认行为：系统上报尺寸后立即提交，使帧按新分辨率绘制，
    /// 而非显示上一帧的拉伸副本。
    ///
    #[test]
    fn a_resize_is_committed_immediately_in_real_time_mode() {
        let mut tracker = ResizeTracker::with_default_settle(extent(800, 600));
        let now = Instant::now();
        assert_eq!(
            tracker.on_resized(extent(900, 600), now),
            ResizeAction::Recreate(extent(900, 600)),
            "the swapchain must follow the window size right away"
        );
        assert!(!tracker.is_dirty());
        assert_eq!(tracker.recreations(), 1);
        assert_eq!(
            tracker.absorbed(),
            0,
            "the real-time mode never absorbs a resize message"
        );
    }

    /// 拖拽会产生大量尺寸事件。在实时模式下每一个都会被提交：
    /// 冻结尺寸会导致整个拖拽期间都显示拉伸帧。
    ///
    #[test]
    fn every_size_of_a_drag_burst_is_committed_in_real_time_mode() {
        let mut tracker = ResizeTracker::with_default_settle(extent(800, 600));
        let now = Instant::now();
        tracker.on_drag_started();
        for width in 801..=820 {
            assert_eq!(
                tracker.on_resized(extent(width, 600), now),
                ResizeAction::Recreate(extent(width, 600)),
                "the swapchain must not freeze while the edge is dragged"
            );
        }
        assert_eq!(tracker.recreations(), 20);
        assert_eq!(tracker.committed(), extent(820, 600));
    }

    /// 延迟模式保留旧行为：在尺寸仍在变化时将其吸收合并。
    ///
    #[test]
    fn a_resize_is_committed_after_the_size_settles() {
        let mut tracker = ResizeTracker::new(extent(800, 600), DEFERRED_SETTLE);
        let now = Instant::now();
        assert_eq!(
            tracker.on_resized(extent(900, 600), now),
            ResizeAction::None,
            "the first message must not trigger a rebuild"
        );
        assert!(tracker.is_dirty());
        assert_eq!(
            tracker.poll(now + Duration::from_millis(5)),
            ResizeAction::None,
            "the size has not settled yet"
        );
        assert_eq!(
            tracker.poll(now + Duration::from_millis(20)),
            ResizeAction::Recreate(extent(900, 600))
        );
        assert!(!tracker.is_dirty());
        assert_eq!(tracker.recreations(), 1);
    }

    #[test]
    fn a_drag_burst_is_absorbed_into_a_single_recreation() {
        let mut tracker = ResizeTracker::new(extent(800, 600), DEFERRED_SETTLE);
        let now = Instant::now();
        tracker.on_drag_started();
        for width in 801..=820 {
            assert_eq!(
                tracker.on_resized(extent(width, 600), now),
                ResizeAction::None,
                "no rebuild may happen while the edge is being dragged"
            );
        }
        assert_eq!(tracker.recreations(), 0);
        // 交换链仍保持旧尺寸：合成器缩放上一帧，因此不会出现黑边。
        //
        assert_eq!(tracker.committed(), extent(800, 600));

        assert_eq!(
            tracker.on_drag_ended(),
            ResizeAction::Recreate(extent(820, 600)),
            "the final size is applied the moment the drag ends"
        );
        assert_eq!(tracker.recreations(), 1);
    }

    /// 驱动已拒绝交换链：稳定窗口已无意义，必须在下一次轮询时立即重建。
    ///
    #[test]
    fn out_of_date_marks_the_resize_tracker_dirty_immediately() {
        let mut tracker = ResizeTracker::new(extent(800, 600), DEFERRED_SETTLE);
        let now = Instant::now();
        assert_eq!(
            tracker.on_resized(extent(900, 600), now),
            ResizeAction::None,
            "the first message must not trigger a rebuild"
        );
        // 在尺寸稳定前驱动拒绝了交换链。
        tracker.mark_out_of_date(extent(900, 600));
        assert_eq!(
            tracker.poll(now + Duration::from_millis(1)),
            ResizeAction::Recreate(extent(900, 600)),
            "an out-of-date swapchain is rebuilt without waiting for the settle window"
        );
        assert!(!tracker.is_dirty());
        assert_eq!(tracker.recreations(), 1);
    }

    /// 即使操作系统尚未上报新尺寸，被驱动拒绝的链仍会触发重建——
    /// 否则窗口将继续停留在陈旧分辨率。
    #[test]
    fn an_out_of_date_chain_is_rebuilt_even_without_a_resize_message() {
        let mut tracker = ResizeTracker::with_default_settle(extent(800, 600));
        let now = Instant::now();
        tracker.mark_out_of_date(extent(1024, 768));
        assert_eq!(tracker.poll(now), ResizeAction::Recreate(extent(1024, 768)));
    }

    #[test]
    fn a_minimised_window_never_produces_an_empty_swapchain() {
        let mut tracker = ResizeTracker::with_default_settle(extent(800, 600));
        let now = Instant::now();
        assert_eq!(tracker.on_resized(extent(0, 0), now), ResizeAction::None);
        assert_eq!(tracker.committed(), extent(800, 600));
        assert_eq!(
            tracker.poll(now + Duration::from_millis(50)),
            ResizeAction::None
        );
    }

    /// 延迟模式在提交前保持渲染尺寸稳定。
    #[test]
    fn the_render_extent_never_changes_before_the_commit() {
        let mut tracker = ResizeTracker::new(extent(800, 600), DEFERRED_SETTLE);
        let now = Instant::now();
        tracker.on_resized(extent(1024, 768), now);
        // 在尺寸稳定期间渲染器继续使用旧尺寸。
        assert_eq!(tracker.committed(), extent(800, 600));
        assert_eq!(tracker.pending(), extent(1024, 768));
        tracker.poll(now + Duration::from_millis(50));
        assert_eq!(tracker.committed(), extent(1024, 768));
    }

    /// 实时模式在系统一上报新尺寸时即切换渲染尺寸——这正是消除拉伸帧的关键。
    ///
    #[test]
    fn the_render_extent_follows_the_window_in_real_time_mode() {
        let mut tracker = ResizeTracker::with_default_settle(extent(800, 600));
        let now = Instant::now();
        tracker.on_resized(extent(1024, 768), now);
        assert_eq!(tracker.committed(), extent(1024, 768));
        assert_eq!(tracker.pending(), extent(1024, 768));
    }

    #[test]
    fn repeated_identical_messages_do_not_restart_the_settle_timer() {
        let mut tracker = ResizeTracker::new(extent(800, 600), DEFERRED_SETTLE);
        let now = Instant::now();
        tracker.on_resized(extent(900, 600), now);
        // 再次收到相同尺寸：不得重启计时器。
        tracker.on_resized(extent(900, 600), now + Duration::from_millis(5));
        assert_eq!(
            tracker.poll(now + Duration::from_millis(20)),
            ResizeAction::Recreate(extent(900, 600))
        );
    }

    #[test]
    fn resize_anchor_maps_all_wmsz_edges_to_expected_wvr_align_flags() {
        let cases = [
            (
                WIN32_WMSZ_LEFT,
                ResizeAnchor::new(true, false),
                WIN32_WVR_ALIGNRIGHT,
                true,
            ),
            (
                WIN32_WMSZ_TOP,
                ResizeAnchor::new(false, true),
                WIN32_WVR_ALIGNBOTTOM,
                true,
            ),
            (
                WIN32_WMSZ_TOPLEFT,
                ResizeAnchor::new(true, true),
                WIN32_WVR_ALIGNRIGHT | WIN32_WVR_ALIGNBOTTOM,
                true,
            ),
            (
                WIN32_WMSZ_TOPRIGHT,
                ResizeAnchor::new(false, true),
                WIN32_WVR_ALIGNBOTTOM,
                true,
            ),
            (
                WIN32_WMSZ_BOTTOMLEFT,
                ResizeAnchor::new(true, false),
                WIN32_WVR_ALIGNRIGHT,
                true,
            ),
            (WIN32_WMSZ_RIGHT, ResizeAnchor::NONE, 0, false),
            (WIN32_WMSZ_BOTTOM, ResizeAnchor::NONE, 0, false),
            (WIN32_WMSZ_BOTTOMRIGHT, ResizeAnchor::NONE, 0, false),
        ];

        for (edge, expected_anchor, expected_flags, expected_active) in cases {
            let anchor = ResizeAnchor::from_wmsz(edge).expect("known WMSZ edge");
            assert_eq!(anchor, expected_anchor, "edge={edge}");
            assert_eq!(anchor.wvr_align_flags(), expected_flags, "edge={edge}");
            assert_eq!(anchor.is_active(), expected_active, "edge={edge}");
            assert_eq!(
                ResizeAnchor::from_bits(anchor.to_bits()),
                anchor,
                "edge={edge} bits round-trip"
            );
        }

        assert_eq!(ResizeAnchor::from_wmsz(0), None);
        assert_eq!(ResizeAnchor::from_wmsz(99), None);
        assert!(!ResizeAnchor::NONE.is_active());
        assert_eq!(ResizeAnchor::NONE.wvr_align_flags(), 0);
    }

    #[test]
    fn resolve_nccalcsize_action_enforces_iconic_fullscreen_zoomed_and_anchor_rules() {
        let top_left = ResizeAnchor::new(true, true);
        let left = ResizeAnchor::new(true, false);
        let top = ResizeAnchor::new(false, true);

        // 最小化优先透传。
        assert_eq!(
            resolve_nccalcsize_action(false, true, false, false, true, top_left),
            NcCalcSizeAction::PassThrough
        );
        assert_eq!(
            resolve_nccalcsize_action(false, true, true, true, true, top_left),
            NcCalcSizeAction::PassThrough
        );
        // 真全屏与 wparam == 0 返回 0。
        assert_eq!(
            resolve_nccalcsize_action(false, false, true, false, true, top_left),
            NcCalcSizeAction::ReturnZero
        );
        assert_eq!(
            resolve_nccalcsize_action(false, false, false, false, false, top_left),
            NcCalcSizeAction::ReturnZero
        );
        // 带原生装饰透传。
        assert_eq!(
            resolve_nccalcsize_action(true, false, false, false, true, top_left),
            NcCalcSizeAction::PassThrough
        );
        // 最大化忽略锚点，返回 0 配合 rcWork 钳制。
        assert_eq!(
            resolve_nccalcsize_action(false, false, false, true, true, top_left),
            NcCalcSizeAction::AdjustAndReturn { wvr_flags: 0 }
        );
        // 非最大化按不动边返回 WVR_ALIGNRIGHT / WVR_ALIGNBOTTOM。
        assert_eq!(
            resolve_nccalcsize_action(false, false, false, false, true, left),
            NcCalcSizeAction::AdjustAndReturn {
                wvr_flags: WIN32_WVR_ALIGNRIGHT,
            }
        );
        assert_eq!(
            resolve_nccalcsize_action(false, false, false, false, true, top),
            NcCalcSizeAction::AdjustAndReturn {
                wvr_flags: WIN32_WVR_ALIGNBOTTOM,
            }
        );
        assert_eq!(
            resolve_nccalcsize_action(false, false, false, false, true, top_left),
            NcCalcSizeAction::AdjustAndReturn {
                wvr_flags: WIN32_WVR_ALIGNRIGHT | WIN32_WVR_ALIGNBOTTOM,
            }
        );
        assert_eq!(
            resolve_nccalcsize_action(false, false, false, false, true, ResizeAnchor::NONE),
            NcCalcSizeAction::AdjustAndReturn { wvr_flags: 0 }
        );
    }

    #[test]
    fn compute_nccalcsize_anchor_offset_tracks_only_active_fixed_edges() {
        // 锚点未激活时，即使原点变化也不产生偏移。
        assert_eq!(
            compute_nccalcsize_anchor_offset(ResizeAnchor::NONE, 200, 150, 180, 120),
            None
        );
        // 仅左边缘拖拽：dx = old_left - new_left，dy 恒为 0。
        let left = ResizeAnchor::new(true, false);
        assert_eq!(
            compute_nccalcsize_anchor_offset(left, 200, 150, 180, 120),
            Some((20.0, 0.0))
        );
        assert_eq!(
            compute_nccalcsize_anchor_offset(left, 200, 150, 200, 120),
            None
        );
        // 仅上边缘拖拽：dx 恒为 0，dy = old_top - new_top。
        let top = ResizeAnchor::new(false, true);
        assert_eq!(
            compute_nccalcsize_anchor_offset(top, 200, 150, 180, 130),
            Some((0.0, 20.0))
        );
        assert_eq!(
            compute_nccalcsize_anchor_offset(top, 200, 150, 180, 150),
            None
        );
        // 左上角拖拽：同时计算两轴偏移，支持向内收缩产生的负值。
        let top_left = ResizeAnchor::new(true, true);
        assert_eq!(
            compute_nccalcsize_anchor_offset(top_left, 200, 150, 215, 165),
            Some((-15.0, -15.0))
        );
        assert_eq!(
            compute_nccalcsize_anchor_offset(top_left, 200, 150, 200, 150),
            None
        );
    }

    #[test]
    fn shared_composition_hook_store_load_and_clear_work() {
        #[derive(Default)]
        struct RecordingHook {
            offsets: Mutex<Vec<(f32, f32)>>,
            opacities: Mutex<Vec<f32>>,
        }

        impl Win32CompositionHook for RecordingHook {
            fn set_visual_offset(&self, dx: f32, dy: f32) {
                self.offsets.lock().unwrap().push((dx, dy));
            }
            fn set_visual_opacity(&self, opacity: f32) {
                self.opacities.lock().unwrap().push(opacity);
            }
        }

        let slot = new_shared_composition_hook();
        assert!(load_composition_hook(&slot).is_none());

        let hook = Arc::new(RecordingHook::default());
        store_composition_hook(&slot, Some(hook.clone()));

        let loaded = load_composition_hook(&slot).expect("hook should be installed");
        loaded.set_visual_offset(12.0, -4.0);
        loaded.set_visual_opacity(0.0);

        assert_eq!(*hook.offsets.lock().unwrap(), vec![(12.0, -4.0)]);
        assert_eq!(*hook.opacities.lock().unwrap(), vec![0.0]);

        store_composition_hook(&slot, None);
        assert!(load_composition_hook(&slot).is_none());
    }
}
