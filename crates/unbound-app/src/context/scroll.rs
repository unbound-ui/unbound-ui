//! lang-allow: 中文注释与文档
//! `AppContext` 的 `scroll` 域方法实现。

use crate::AppContext;
use crate::EdgeAutoScrollLease;
use crate::ScrollCommand;
use crate::scrollbar_is_hovered;
use crate::scrollbar_thumb_rect_for;
use crate::scrollbar_track_rect_for;
use unbound_math::Rect;
use unbound_math::Vec2;

impl AppContext {
    /// 只读查询运行时托管的 `ScrollableArea` 当前视觉滚动偏移（未注册过时返回 `Vec2::ZERO`）。
    ///
    /// 若待消费滚动命令队列中存在针对 `area_id` 的最新立即定位（`ScrollTo`）或重置（`Reset`），
    /// 立即返回按当前滚动边界夹紧后的目标偏移，消除与帧尾 `flush_scroll_commands` 之间的 1 帧陈旧回读竞态。
    #[must_use]
    pub fn scroll_offset(&self, area_id: u64) -> Vec2 {
        for cmd in self.scroll_commands.iter().rev() {
            match cmd {
                ScrollCommand::Reset { id } if *id == area_id => {
                    return Vec2::ZERO;
                }
                ScrollCommand::ScrollTo {
                    id,
                    offset,
                    immediate: true,
                } if *id == area_id => {
                    let areas = self.scroll_areas.borrow();
                    if let Some(area) = areas.iter().rev().find(|a| a.id == area_id) {
                        return area.to_scroll_view_desc().clamp_offset(*offset);
                    }
                    let mut fallback = unbound_widgets::ScrollViewDesc::new(
                        Rect::new(0.0, 0.0, 1.0, 1.0),
                        Vec2::new(offset.x.max(0.0) + 1.0, offset.y.max(0.0) + 1.0),
                    );
                    fallback.axis = unbound_widgets::ScrollAxis::Both;
                    return fallback.clamp_offset(*offset);
                }
                _ => {}
            }
        }
        self.widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(area_id)
            .map_or(Vec2::ZERO, unbound_widgets::ScrollState::offset)
    }

    /// 只读查询运行时托管的 `ScrollableArea` 最大可滚距离（未注册过时返回 `Vec2::ZERO`）。
    #[must_use]
    pub fn scroll_max_offset(&self, area_id: u64) -> Vec2 {
        self.scroll_areas
            .borrow()
            .iter()
            .rev()
            .find(|area| area.id == area_id)
            .map_or(Vec2::ZERO, |area| area.to_scroll_view_desc().max_offset())
    }

    #[must_use]
    pub fn is_scrollbar_hovered(&self, key: u64) -> bool {
        let areas = self.scroll_areas.borrow();
        let store = self.widget_state.borrow();
        scrollbar_is_hovered(&areas, &store, self.hovered, self.pointer, key)
    }

    /// 查询指定滚动区域在给定坐标轴上的可见滚动条轨道矩形（隐藏或未溢出时返回 `None`）。
    #[must_use]
    pub fn scrollbar_track_rect(
        &self,
        key: u64,
        axis: unbound_widgets::ScrollbarAxis,
    ) -> Option<Rect> {
        let areas = self.scroll_areas.borrow();
        let store = self.widget_state.borrow();
        scrollbar_track_rect_for(&areas, &store, key, axis)
    }

    /// 查询指定滚动区域在给定坐标轴上的可见滚动条滑块命中矩形（隐藏或未溢出时返回 `None`）。
    #[must_use]
    pub fn scrollbar_thumb_rect(
        &self,
        key: u64,
        axis: unbound_widgets::ScrollbarAxis,
    ) -> Option<Rect> {
        let areas = self.scroll_areas.borrow();
        let store = self.widget_state.borrow();
        scrollbar_thumb_rect_for(&areas, &store, key, axis)
    }

    /// 立即将指定 `ScrollableArea` 跳转至目标绝对偏移（运行时自动按当前边界夹紧）。
    pub fn scroll_to(&mut self, area_id: u64, offset: Vec2) {
        self.scroll_commands.push(ScrollCommand::ScrollTo {
            id: area_id,
            offset,
            immediate: true,
        });
    }

    /// 平滑滚动指定 `ScrollableArea` 至目标绝对偏移。
    pub fn scroll_to_smooth(&mut self, area_id: u64, offset: Vec2) {
        self.scroll_commands.push(ScrollCommand::ScrollTo {
            id: area_id,
            offset,
            immediate: false,
        });
    }

    /// 按相对增量立即推进指定 `ScrollableArea` 的滚动偏移。
    pub fn scroll_by(&mut self, area_id: u64, delta: Vec2) {
        self.scroll_commands.push(ScrollCommand::ScrollBy {
            id: area_id,
            delta,
            immediate: true,
        });
    }

    /// 以最小位移将内容空间内的 `target` 矩形滚入指定 `ScrollableArea` 的可见视口。
    pub fn scroll_into_view(&mut self, area_id: u64, target: Rect) {
        self.scroll_commands.push(ScrollCommand::ScrollIntoView {
            id: area_id,
            target,
            immediate: true,
        });
    }

    /// 立即将指定 `ScrollableArea` 的滚动偏移重置为零（例如切换页面时调用）。
    pub fn reset_scroll(&mut self, area_id: u64) {
        self.scroll_commands
            .push(ScrollCommand::Reset { id: area_id });
    }

    /// 通知指定持久化滚动区异步内容已加载完成，允许挂起的 `ScrollRestoreTicket` 立即落位。
    pub fn mark_scroll_content_ready(&mut self, key: impl Into<unbound_widgets::PersistKey>) {
        self.scroll_commands
            .push(ScrollCommand::MarkContentReady { key: key.into() });
    }

    /// 按业务锚点覆写挂起 `ScrollRestoreTicket` 的目标偏移并立即允许落位。
    pub fn override_pending_scroll_target(
        &mut self,
        key: impl Into<unbound_widgets::PersistKey>,
        offset: Vec2,
    ) {
        self.scroll_commands
            .push(ScrollCommand::OverridePendingTarget {
                key: key.into(),
                offset,
            });
    }

    /// 程序化设置指定滚动容器键的物理滚动偏移（下一帧布局时自动按内容边界钳制）。
    pub fn set_scroll_offset(&self, key: u64, offset: Vec2) {
        let mut store = self.widget_state.borrow_mut();
        let st = store.entry::<unbound_widgets::ScrollState>(key);
        st.set_offset_unclamped(offset);
    }

    /// 查询指定滚动容器当前是否正处于滚动条滑块拖拽态。
    #[must_use]
    pub fn is_scrollbar_dragging(&self, key: u64) -> bool {
        self.widget_state
            .borrow()
            .get::<unbound_widgets::ScrollState>(key)
            .is_some_and(|st| st.dragging().is_some())
    }

    /// 查询当前帧任意托管滚动容器是否正处于滚动条滑块拖拽态。
    #[must_use]
    pub fn is_any_scrollbar_dragging(&self) -> bool {
        let areas = self.scroll_areas.borrow();
        let logical = self.logical_viewports.borrow();
        let store = self.widget_state.borrow();
        areas.iter().any(|area| {
            store
                .get::<unbound_widgets::ScrollState>(area.id)
                .is_some_and(|st| st.dragging().is_some())
        }) || logical.iter().any(|area| {
            store
                .get::<unbound_widgets::LogicalScrollbar>(area.id)
                .is_some_and(unbound_widgets::LogicalScrollbar::is_dragging)
        })
    }

    /// 报告当前处理器消费了多少滚轮增量。
    ///
    /// 运行时从总增量中减去该值，并将剩余量提供给指针下方的下一个区域，
    /// 嵌套滚动区域正是借此将多余滚轮事件传递给外层滚动容器。
    ///
    pub fn consume_scroll(&mut self, delta: Vec2) {
        self.scroll_consumed += delta;
    }

    /// 设置或更新当前活跃的边缘自动滚动租约（传 `None` 等价于 [`Self::clear_edge_autoscroll`]）。
    ///
    /// 租约激活且指针位于可滚动轴边缘热区（未触及边界）时，运行时会将 `WaitUntil` 唤醒间隔
    /// 缩短至 `8ms`，并在每帧渲染与 `Tick` 之前推进目标 `ScrollState` 并派发 [`AppEvent::ScrollChanged`]。
    pub fn set_edge_autoscroll(&mut self, lease: Option<EdgeAutoScrollLease>) {
        self.edge_autoscroll = lease;
        self.edge_autoscroll_request = Some(lease);
    }

    /// 清除当前活跃的边缘自动滚动租约。
    pub fn clear_edge_autoscroll(&mut self) {
        self.set_edge_autoscroll(None);
    }

    /// 查询当前活跃的边缘自动滚动租约。
    #[must_use]
    pub const fn edge_autoscroll(&self) -> Option<EdgeAutoScrollLease> {
        self.edge_autoscroll
    }
}
