use crate::AppContext;
use unbound_math::Vec2;

impl AppContext {
    #[must_use]
    pub fn is_node_in_overlay(&self, node: u64) -> bool {
        self.overlay_nodes.borrow().contains(&node)
    }

    #[must_use]
    pub fn is_point_in_overlay(&self, pos: Vec2) -> bool {
        let rects = self.overlay_rects.borrow();
        if rects.is_empty() {
            return false;
        }
        rects.iter().any(|rect| rect.contains_point(pos))
    }

    #[must_use]
    pub const fn should_suppress_hover_preview(&self) -> bool {
        self.hover_preview_suppressed
    }
}
