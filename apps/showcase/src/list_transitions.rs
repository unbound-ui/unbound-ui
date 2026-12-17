//! Showcase 展厅过滤网格（组件目录 Hub、图标目录）的统一 FLIP 布局过渡控制器。
//!
//! 严格复用 ADR-0129 同源原语 [`unbound_widgets::WidgetLayoutTransition`]，
//! 不引入任何第二套弹簧或状态机；动画帧推进由 [`crate::state::GalleryState::tick`] 统一驱动，
//! 收敛后自动恢复 0-FPS 空闲休眠。

use unbound_anim::{LayoutItemSnapshot, LayoutItemTransform, LayoutTransitionAxis, MotionPolicy};
use unbound_math::{Rect, Vec2};
use unbound_widgets::{
    WidgetLayoutTransition, WidgetLayoutTransitionSnapshot, stable_layout_item_key,
};

/// Showcase 展厅各过滤网格共享的 FLIP 布局过渡控制器集合。
#[derive(Debug)]
pub struct ShowcaseListTransitions {
    /// 组件目录 Hub 过滤网格（`draw_components_hub`）。
    pub components_hub: WidgetLayoutTransition,
    /// Fluent 单色图标分类网格（`draw_section_fluent`）。
    pub icons_fluent: WidgetLayoutTransition,
    /// Fluent Color 彩色图标分类网格（`draw_section_fluent_color`）。
    pub icons_fluent_color: WidgetLayoutTransition,
    /// Duotone 双色预设图标分类网格（`draw_section_duotone_catalog`）。
    pub icons_duotone: WidgetLayoutTransition,
    /// 当前生效的动效策略（由壳层与运行时 `AppContext::motion_policy` 同步）。
    motion_policy: MotionPolicy,
}

impl Default for ShowcaseListTransitions {
    fn default() -> Self {
        Self::new()
    }
}

impl ShowcaseListTransitions {
    /// 创建默认的展厅过滤网格 FLIP 控制器集合。
    #[must_use]
    pub fn new() -> Self {
        Self {
            components_hub: WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical),
            icons_fluent: WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical),
            icons_fluent_color: WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical),
            icons_duotone: WidgetLayoutTransition::new(LayoutTransitionAxis::Vertical),
            motion_policy: MotionPolicy::normal(),
        }
    }

    /// 同步当前全局动效策略（开启 `reduced_motion` 时下一帧对账与步进立即 0ms 瞬切）。
    pub fn set_motion_policy(&mut self, policy: MotionPolicy) {
        self.motion_policy = policy;
    }

    /// 返回当前生效的动效策略。
    #[must_use]
    pub const fn motion_policy(&self) -> MotionPolicy {
        self.motion_policy
    }

    /// 检查是否存在任意仍处于活跃 FLIP 过渡中的过滤网格。
    #[must_use]
    pub fn is_animating(&self) -> bool {
        self.components_hub.is_animating()
            || self.icons_fluent.is_animating()
            || self.icons_fluent_color.is_animating()
            || self.icons_duotone.is_animating()
    }

    /// 以真实帧间隔推进所有活跃中的过滤网格 FLIP 弹簧。
    ///
    /// 若本帧有任一控制器在步进前或步进后处于活跃状态，返回 `true`（确保收敛尾帧完成最后一次重绘）；
    /// 当全部网格收敛静止后返回 `false`，维持 0-FPS 空闲休眠契约。
    pub fn step(&mut self, dt_secs: f32) -> bool {
        let safe_dt = if dt_secs.is_finite() && dt_secs > 0.0 {
            dt_secs.min(0.1)
        } else {
            0.0
        };
        let policy = self.motion_policy;
        let mut any_active = false;
        for ctrl in [
            &mut self.components_hub,
            &mut self.icons_fluent,
            &mut self.icons_fluent_color,
            &mut self.icons_duotone,
        ] {
            if ctrl.is_animating() {
                any_active = true;
                let _ = ctrl.step(safe_dt, policy);
            }
        }
        any_active || self.is_animating()
    }

    /// 对账组件目录 Hub 网格布局快照。
    pub fn reconcile_components_hub(
        &mut self,
        snapshot: &WidgetLayoutTransitionSnapshot,
        dataset_epoch: u64,
    ) -> bool {
        self.components_hub.reconcile_auto_main_axis(
            snapshot,
            dataset_epoch,
            false,
            self.motion_policy,
        )
    }

    /// 对账 Fluent 单色图标网格布局快照。
    pub fn reconcile_icons_fluent(
        &mut self,
        snapshot: &WidgetLayoutTransitionSnapshot,
        dataset_epoch: u64,
    ) -> bool {
        self.icons_fluent.reconcile_auto_main_axis(
            snapshot,
            dataset_epoch,
            false,
            self.motion_policy,
        )
    }

    /// 对账 Fluent Color 彩色图标网格布局快照。
    pub fn reconcile_icons_fluent_color(
        &mut self,
        snapshot: &WidgetLayoutTransitionSnapshot,
        dataset_epoch: u64,
    ) -> bool {
        self.icons_fluent_color.reconcile_auto_main_axis(
            snapshot,
            dataset_epoch,
            false,
            self.motion_policy,
        )
    }

    /// 对账 Duotone 双色预设图标网格布局快照。
    pub fn reconcile_icons_duotone(
        &mut self,
        snapshot: &WidgetLayoutTransitionSnapshot,
        dataset_epoch: u64,
    ) -> bool {
        self.icons_duotone.reconcile_auto_main_axis(
            snapshot,
            dataset_epoch,
            false,
            self.motion_policy,
        )
    }
}

/// 将 FLIP 平移增量应用到绘制矩形（仅平移不改变几何宽高，保持文字与图标清晰）。
#[inline]
#[must_use]
pub fn apply_flip_rect_offset(rect: Rect, transform: Option<LayoutItemTransform>) -> Rect {
    let Some(t) = transform.filter(|tr| !tr.is_spatial_identity()) else {
        return rect;
    };
    Rect::new(
        rect.origin.x + t.offset_x,
        rect.origin.y + t.offset_y,
        rect.size.x,
        rect.size.y,
    )
}

/// 生成组件目录 Hub 已实现控件卡片的稳定业务键。
#[inline]
#[must_use]
pub fn hub_implemented_stable_key(id_debug_name: &str) -> u64 {
    stable_layout_item_key("showcase.hub.impl", id_debug_name)
}

/// 生成组件目录 Hub 规划占位控件卡片的稳定业务键。
#[inline]
#[must_use]
pub fn hub_planned_stable_key(roadmap_name: &str) -> u64 {
    stable_layout_item_key("showcase.hub.planned", roadmap_name)
}

/// 生成 Fluent 单色图标网格卡片的稳定业务键。
#[inline]
#[must_use]
pub fn fluent_icon_stable_key(icon_name: &str) -> u64 {
    stable_layout_item_key("showcase.icons.fluent", icon_name)
}

/// 生成 Fluent Color 彩色图标网格卡片的稳定业务键。
#[inline]
#[must_use]
pub fn fluent_color_icon_stable_key(icon_name: &str) -> u64 {
    stable_layout_item_key("showcase.icons.fluent_color", icon_name)
}

/// 生成 Duotone 双色预设图标网格卡片的稳定业务键。
#[inline]
#[must_use]
pub fn duotone_preset_stable_key(preset_name: &str) -> u64 {
    stable_layout_item_key("showcase.icons.duotone", preset_name)
}

/// 构建展厅网格的标准 `WidgetLayoutTransitionSnapshot` 辅助函数。
#[inline]
#[must_use]
pub fn new_grid_snapshot(
    viewport_size: Vec2,
    scroll_offset_y: f32,
) -> WidgetLayoutTransitionSnapshot {
    let mut snapshot = WidgetLayoutTransitionSnapshot::empty(
        Rect::new(0.0, 0.0, viewport_size.x, viewport_size.y),
        LayoutTransitionAxis::Vertical,
    );
    snapshot.scroll_offset = Vec2::new(0.0, scroll_offset_y);
    snapshot
}

/// 向展厅网格 FLIP 快照推入一条可见条目。
#[inline]
pub fn push_grid_item(snapshot: &mut WidgetLayoutTransitionSnapshot, key: u64, rect: Rect) {
    push_grid_item_with_visibility(snapshot, key, rect, true);
}

/// 向展厅网格 FLIP 快照推入一条带真实视口可见性的条目。
///
/// 视口外条目（`visible == false`）在筛选后迁入视口时将走 `EnterOffscreen` 短距滑入，
/// 避免把数千像素外的旧坐标直接当作重排位移叠加到首帧命中区导致卡片被视口裁剪。
#[inline]
pub fn push_grid_item_with_visibility(
    snapshot: &mut WidgetLayoutTransitionSnapshot,
    key: u64,
    rect: Rect,
    visible: bool,
) {
    snapshot
        .items
        .push(LayoutItemSnapshot::new(key, rect, visible));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn showcase_grid_filter_triggers_flip_and_converges_to_idle() {
        let mut transitions = ShowcaseListTransitions::new();
        let k_a = hub_implemented_stable_key("Button");
        let k_b = hub_implemented_stable_key("Toggle");
        let k_c = hub_implemented_stable_key("Slider");

        let mut snap1 = new_grid_snapshot(Vec2::new(800.0, 600.0), 0.0);
        push_grid_item(&mut snap1, k_a, Rect::new(0.0, 0.0, 200.0, 120.0));
        push_grid_item(&mut snap1, k_b, Rect::new(212.0, 0.0, 200.0, 120.0));
        push_grid_item(&mut snap1, k_c, Rect::new(424.0, 0.0, 200.0, 120.0));
        assert!(!transitions.reconcile_components_hub(&snap1, 0));

        // 过滤移除中间项 Toggle 后，Slider 左移至第 2 列应触发平滑 FLIP 位移。
        let mut snap2 = new_grid_snapshot(Vec2::new(800.0, 600.0), 0.0);
        push_grid_item(&mut snap2, k_a, Rect::new(0.0, 0.0, 200.0, 120.0));
        push_grid_item(&mut snap2, k_c, Rect::new(212.0, 0.0, 200.0, 120.0));
        assert!(transitions.reconcile_components_hub(&snap2, 0));
        let tf = transitions
            .components_hub
            .item_transform(k_c)
            .expect("reflowed item should carry FLIP transform");
        assert!(
            tf.offset_x > 100.0,
            "expected positive horizontal FLIP delta, got {}",
            tf.offset_x
        );

        // 连续步进直至完全收敛，收敛后应返回 false 保持 0-FPS 空闲。
        for _ in 0..120 {
            if !transitions.step(1.0 / 60.0) {
                break;
            }
        }
        assert!(!transitions.is_animating());
        assert!(!transitions.step(1.0 / 60.0));
    }

    #[test]
    fn showcase_reduced_motion_snaps_instantly() {
        let mut transitions = ShowcaseListTransitions::new();
        transitions.set_motion_policy(MotionPolicy::reduced());
        let k_a = duotone_preset_stable_key("NewAdd");
        let k_b = duotone_preset_stable_key("Copy");

        let mut snap1 = new_grid_snapshot(Vec2::new(800.0, 600.0), 0.0);
        push_grid_item(&mut snap1, k_a, Rect::new(0.0, 0.0, 80.0, 84.0));
        push_grid_item(&mut snap1, k_b, Rect::new(88.0, 0.0, 80.0, 84.0));
        assert!(!transitions.reconcile_icons_duotone(&snap1, 0));

        let mut snap2 = new_grid_snapshot(Vec2::new(800.0, 600.0), 0.0);
        push_grid_item(&mut snap2, k_b, Rect::new(0.0, 0.0, 80.0, 84.0));
        assert!(!transitions.reconcile_icons_duotone(&snap2, 0));
        assert!(!transitions.is_animating());
    }
}
