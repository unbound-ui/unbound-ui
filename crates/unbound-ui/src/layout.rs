//! 高层流式布局、交互路由与临时滚动助手。
//!
//! 为基于 `unbound-ui` 门面构建的桌面应用提供零分配、零样板的常用布局与交互能力：
//! - [`VStack`] / [`HStack`]：纵向与横向流式矩形分配器（支持左右双向停靠与剩余空间获取）；
//! - [`WidgetRouter`]：单帧热区收集器 + 悬停态推导器（配合 `FramePacer` 保持静止零重绘）；
//! - [`ScrollState`]：显式遵循 ADR-0062 临时语义（纯内存、零磁盘 I/O）的垂直滚动状态。

use unbound_math::{Rect, Vec2};
use unbound_widgets::{ControlState, PointerPhase};

/// 纵向流式布局分配器（从上到下按间距依次切分矩形）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VStack {
    bounds: Rect,
    cursor_y: f32,
    gap: f32,
}

impl VStack {
    /// 在 `bounds` 内创建纵向流式分配器，`gap` 为相邻子项间距。
    #[must_use]
    pub const fn new(bounds: Rect, gap: f32) -> Self {
        Self {
            bounds,
            cursor_y: bounds.origin.y,
            gap: if gap.is_finite() && gap > 0.0 {
                gap
            } else {
                0.0
            },
        }
    }

    /// 分配下一个高度为 `height` 的子项矩形；若剩余高度不足则返回 `None`。
    pub fn next(&mut self, height: f32) -> Option<Rect> {
        if !height.is_finite() {
            return None;
        }
        let h = height.max(0.0);
        let bottom = self.bounds.origin.y + self.bounds.size.y;
        if self.cursor_y + h > bottom {
            return None;
        }
        let rect = Rect::new(self.bounds.origin.x, self.cursor_y, self.bounds.size.x, h);
        self.cursor_y += h + self.gap;
        Some(rect)
    }

    /// 分配剩余全部垂直空间作为最后一个子项（如日志终端或列表区）。
    #[must_use]
    pub fn take_remaining(&mut self) -> Rect {
        let bottom = self.bounds.origin.y + self.bounds.size.y;
        let h = (bottom - self.cursor_y).max(0.0);
        let rect = Rect::new(self.bounds.origin.x, self.cursor_y, self.bounds.size.x, h);
        self.cursor_y = bottom;
        rect
    }

    /// 返回当前纵坐标游标。
    #[must_use]
    pub const fn cursor_y(&self) -> f32 {
        self.cursor_y
    }

    /// 返回剩余可用高度。
    #[must_use]
    pub fn remaining_height(&self) -> f32 {
        (self.bounds.origin.y + self.bounds.size.y - self.cursor_y).max(0.0)
    }
}

/// 横向流式布局分配器（支持从左到右与从右到左双向停靠，常用于工具栏与卡片右侧操作区）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HStack {
    bounds: Rect,
    left_x: f32,
    right_x: f32,
    gap: f32,
}

impl HStack {
    /// 在 `bounds` 内创建横向流式分配器，`gap` 为相邻子项间距。
    #[must_use]
    pub fn new(bounds: Rect, gap: f32) -> Self {
        Self {
            bounds,
            left_x: bounds.origin.x,
            right_x: bounds.origin.x + bounds.size.x,
            gap: if gap.is_finite() && gap > 0.0 {
                gap
            } else {
                0.0
            },
        }
    }

    /// 从左侧分配一个宽度为 `width` 的矩形；剩余宽度不足时返回 `None`。
    pub fn next_left(&mut self, width: f32) -> Option<Rect> {
        if !width.is_finite() {
            return None;
        }
        let w = width.max(0.0);
        if self.left_x + w > self.right_x {
            return None;
        }
        let rect = Rect::new(self.left_x, self.bounds.origin.y, w, self.bounds.size.y);
        self.left_x += w + self.gap;
        Some(rect)
    }

    /// 从右侧停靠分配一个宽度为 `width` 的矩形；剩余宽度不足时返回 `None`。
    pub fn next_right(&mut self, width: f32) -> Option<Rect> {
        if !width.is_finite() {
            return None;
        }
        let w = width.max(0.0);
        if self.right_x - w < self.left_x {
            return None;
        }
        self.right_x -= w;
        let rect = Rect::new(self.right_x, self.bounds.origin.y, w, self.bounds.size.y);
        self.right_x -= self.gap;
        Some(rect)
    }

    /// 返回左右游标之间的剩余水平空间。
    #[must_use]
    pub fn remaining(&self) -> Rect {
        Rect::new(
            self.left_x,
            self.bounds.origin.y,
            (self.right_x - self.left_x).max(0.0),
            self.bounds.size.y,
        )
    }
}

/// 轻量内容区交互热区与悬停态路由器。
///
/// 在每帧绘制时通过 [`Self::register`] 登记控件热区，借助 [`Self::control_state`]
/// 自动为标准控件生成 `Hovered` / `Idle` 状态；在 `on_pointer_move` 中仅当悬停目标
/// 发生变化时返回 `true`，配合 `FramePacer` 保持静止零重绘。
#[derive(Clone, Debug)]
pub struct WidgetRouter<A> {
    targets: Vec<(Rect, A)>,
    cursor: Option<Vec2>,
    hovered: Option<A>,
}

impl<A> Default for WidgetRouter<A> {
    fn default() -> Self {
        Self::new()
    }
}

impl<A> WidgetRouter<A> {
    /// 创建空路由器。
    #[must_use]
    pub const fn new() -> Self {
        Self {
            targets: Vec::new(),
            cursor: None,
            hovered: None,
        }
    }

    /// 在新一帧开始绘制前清空上一帧热区表（保留当前指针坐标与悬停态）。
    pub fn begin_frame(&mut self) {
        self.targets.clear();
    }

    /// 登记一个交互热区（后登记者命中优先级更高，适合卡片内嵌子按钮场景）。
    pub fn register(&mut self, rect: Rect, action: A) {
        self.targets.push((rect, action));
    }

    /// 返回当前记录的指针逻辑坐标。
    #[must_use]
    pub const fn cursor(&self) -> Option<Vec2> {
        self.cursor
    }

    /// 基于当前指针位置推导某矩形对应的 [`ControlState`]。
    #[must_use]
    pub fn control_state(&self, rect: Rect, selected: bool, disabled: bool) -> ControlState {
        let phase = if disabled {
            PointerPhase::Idle
        } else if self.cursor.is_some_and(|p| point_in_rect(p, rect)) {
            PointerPhase::Hovered
        } else {
            PointerPhase::Idle
        };
        ControlState {
            phase,
            focused: false,
            focus_visible: false,
            disabled,
            selected,
        }
    }
}

impl<A: Clone + PartialEq> WidgetRouter<A> {
    /// 零克隆借用版命中检测，供 `on_pointer_move` 热路径复用。
    fn hit_test_ref(&self, point: Vec2) -> Option<&A> {
        self.targets
            .iter()
            .rev()
            .find_map(|(rect, action)| point_in_rect(point, *rect).then_some(action))
    }

    /// 从顶层到底层执行点命中检测，返回首个命中的动作。
    #[must_use]
    pub fn hit_test(&self, point: Vec2) -> Option<A> {
        self.hit_test_ref(point).cloned()
    }

    /// 更新指针坐标并检测悬停动作是否发生变化；返回 `true` 时调用方应请求重绘。
    pub fn on_pointer_move(&mut self, point: Vec2) -> bool {
        self.cursor = Some(point);
        let next = self.hit_test_ref(point);
        if next != self.hovered.as_ref() {
            self.hovered = next.cloned();
            true
        } else {
            false
        }
    }
}

/// 纯内存垂直滚动偏移状态（显式遵循 ADR-0062 临时语义，不引入任何磁盘 I/O）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollState {
    offset_y: f32,
}

impl ScrollState {
    /// 创建位于顶部的临时滚动状态。
    #[must_use]
    pub const fn new() -> Self {
        Self { offset_y: 0.0 }
    }

    /// 当前垂直滚动偏移量（逻辑像素，`>= 0.0`）。
    #[must_use]
    pub const fn offset_y(&self) -> f32 {
        self.offset_y
    }

    /// 按垂直增量更新滚动偏移并钳制在 `[0, max_scroll]`；偏移变化时返回 `true`。
    pub fn scroll_by(&mut self, delta_y: f32, content_height: f32, viewport_height: f32) -> bool {
        if !delta_y.is_finite() || !content_height.is_finite() || !viewport_height.is_finite() {
            return false;
        }
        let max_scroll = (content_height - viewport_height).max(0.0);
        let next = (self.offset_y + delta_y).clamp(0.0, max_scroll);
        if (next - self.offset_y).abs() > 1e-3 {
            self.offset_y = next;
            true
        } else {
            false
        }
    }

    /// 重置滚动偏移至顶部。
    pub fn reset(&mut self) {
        self.offset_y = 0.0;
    }
}

fn point_in_rect(point: Vec2, rect: Rect) -> bool {
    point.x >= rect.origin.x
        && point.x <= rect.origin.x + rect.size.x
        && point.y >= rect.origin.y
        && point.y <= rect.origin.y + rect.size.y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vstack_and_hstack_allocate_non_overlapping_rects() {
        let mut vs = VStack::new(Rect::new(10.0, 20.0, 400.0, 200.0), 8.0);
        let r1 = vs.next(44.0).expect("first row");
        let r2 = vs.next(68.0).expect("second row");
        assert_eq!(r1, Rect::new(10.0, 20.0, 400.0, 44.0));
        assert_eq!(r2, Rect::new(10.0, 72.0, 400.0, 68.0));
        let rem = vs.take_remaining();
        assert_eq!(rem, Rect::new(10.0, 148.0, 400.0, 72.0));
        assert_eq!(vs.remaining_height(), 0.0);

        let mut hs = HStack::new(Rect::new(0.0, 0.0, 300.0, 32.0), 8.0);
        let left = hs.next_left(80.0).expect("left item");
        let right = hs.next_right(100.0).expect("right item");
        assert_eq!(left, Rect::new(0.0, 0.0, 80.0, 32.0));
        assert_eq!(right, Rect::new(200.0, 0.0, 100.0, 32.0));
        assert!(hs.next_left(120.0).is_none());
    }

    #[test]
    fn widget_router_tracks_hover_transitions_and_topmost_hit() {
        let mut router = WidgetRouter::new();
        let card = Rect::new(0.0, 0.0, 400.0, 68.0);
        let btn = Rect::new(300.0, 20.0, 80.0, 28.0);
        router.register(card, "select-card");
        router.register(btn, "click-btn");

        assert!(router.on_pointer_move(Vec2::new(50.0, 30.0)));
        assert!(!router.on_pointer_move(Vec2::new(60.0, 30.0)));
        assert_eq!(router.hit_test(Vec2::new(320.0, 30.0)), Some("click-btn"));
        assert!(router.on_pointer_move(Vec2::new(320.0, 30.0)));
        assert_eq!(
            router.control_state(btn, false, false).phase,
            PointerPhase::Hovered
        );
    }

    #[test]
    fn scroll_state_clamps_within_bounds() {
        let mut scroll = ScrollState::new();
        assert!(scroll.scroll_by(120.0, 500.0, 200.0));
        assert_eq!(scroll.offset_y(), 120.0);
        assert!(scroll.scroll_by(999.0, 500.0, 200.0));
        assert_eq!(scroll.offset_y(), 300.0);
        assert!(!scroll.scroll_by(50.0, 500.0, 200.0));
        scroll.reset();
        assert_eq!(scroll.offset_y(), 0.0);
    }

    #[test]
    fn stacks_and_scroll_guard_non_finite_inputs() {
        let mut vs = VStack::new(Rect::new(0.0, 0.0, 100.0, 100.0), f32::INFINITY);
        assert!(vs.next(f32::NAN).is_none());
        assert!(vs.next(f32::INFINITY).is_none());
        assert_eq!(vs.next(20.0), Some(Rect::new(0.0, 0.0, 100.0, 20.0)));
        // 非有限 gap 应回退为 0.0，不污染后续游标。
        assert_eq!(vs.cursor_y(), 20.0);

        let mut hs = HStack::new(Rect::new(0.0, 0.0, 100.0, 32.0), f32::NAN);
        assert!(hs.next_left(f32::NAN).is_none());
        assert!(hs.next_right(f32::INFINITY).is_none());
        assert_eq!(hs.next_left(30.0), Some(Rect::new(0.0, 0.0, 30.0, 32.0)));

        let mut scroll = ScrollState::new();
        assert!(!scroll.scroll_by(f32::NAN, 500.0, 200.0));
        assert!(!scroll.scroll_by(10.0, f32::INFINITY, 200.0));
        assert_eq!(scroll.offset_y(), 0.0);
    }

    #[test]
    fn widget_router_avoids_cloning_when_hover_target_is_unchanged() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};

        #[derive(Debug)]
        struct CountingAction {
            id: u32,
            clones: Arc<AtomicUsize>,
        }

        impl PartialEq for CountingAction {
            fn eq(&self, other: &Self) -> bool {
                self.id == other.id
            }
        }

        impl Clone for CountingAction {
            fn clone(&self) -> Self {
                self.clones.fetch_add(1, Ordering::Relaxed);
                Self {
                    id: self.id,
                    clones: Arc::clone(&self.clones),
                }
            }
        }

        let clones = Arc::new(AtomicUsize::new(0));
        let mut router = WidgetRouter::new();
        router.register(
            Rect::new(0.0, 0.0, 200.0, 40.0),
            CountingAction {
                id: 1,
                clones: Arc::clone(&clones),
            },
        );

        // 首次移入悬停目标克隆 1 次。
        assert!(router.on_pointer_move(Vec2::new(10.0, 10.0)));
        assert_eq!(clones.load(Ordering::Relaxed), 1);

        // 同一热区内连续移动 10 次应保持 0 次额外克隆。
        for i in 0..10 {
            assert!(!router.on_pointer_move(Vec2::new(15.0 + i as f32, 12.0)));
        }
        assert_eq!(clones.load(Ordering::Relaxed), 1);
    }
}
