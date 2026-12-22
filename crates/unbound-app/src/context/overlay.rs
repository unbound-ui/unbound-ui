//! lang-allow: 中文注释与文档
//! `AppContext` 的 `overlay` 域方法实现。

use crate::AppContext;
use unbound_math::Vec2;

impl AppContext {
    /// 判定给定节点是否位于任意活跃浮层子树内。
    ///
    /// 覆盖声明式 `overlay_layer`、`PORTAL_ROOT` / `PORTAL_LAYER`、上下文菜单与 `Select` 弹层等；
    /// 浮层关闭后会立即从快照中清理，避免返回陈旧状态。
    #[must_use]
    pub fn is_node_in_overlay(&self, node: u64) -> bool {
        self.overlay_nodes.borrow().contains(&node)
    }

    /// 判定给定视口坐标是否落入任意活跃浮层区域内。
    ///
    /// 覆盖 `overlays.stack()` 中可见浮层的布局/容器矩形、活跃上下文菜单、
    /// `Select` 弹层以及任意活跃的 `PORTAL_ROOT` 浮层区域；无活跃浮层时快速返回 `false`。
    #[must_use]
    pub fn is_point_in_overlay(&self, pos: Vec2) -> bool {
        let rects = self.overlay_rects.borrow();
        if rects.is_empty() {
            return false;
        }
        rects.iter().any(|rect| rect.contains_point(pos))
    }

    /// 判定当前窗口是否因存在活跃 `Menu` / `Popover` / `Modal` 而应抑制并收起悬停预览（ADR-0147）。
    #[must_use]
    pub const fn should_suppress_hover_preview(&self) -> bool {
        self.hover_preview_suppressed
    }
}
